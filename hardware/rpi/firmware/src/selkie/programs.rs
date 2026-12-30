//! Selkie's programs on the Mini: the factory's, which are built in and
//! read-only (bank 0), and 128 user slots (bank 1), in `selkie/` under the
//! Rev2's program directory.
//!
//! A slot is `<slot>.json`: a patch file of the desktop app, with the patch's
//! name in it. A slot with no file is empty. Beside the slots, `edit.json`
//! and `last` keep what plays, as Hesper's do.
//!
//! The Mini does not play Selkie's patterns. Those of the program that was
//! loaded are kept by the writing thread and saved with the sound, so that a
//! patch file from the desktop does not lose them.

use std::{
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

use noctum_core::sequencer::PatternBank;
use noctum_selkie::{
    FACTORY_PATCHES, Multi, Patch, PatchName, Program,
    preset::json::{self, File},
};

use crate::programs::PROGRAM_STACK_BYTES;

pub const FACTORY_BANK: u8 = 0;
pub const USER_BANK: u8 = 1;
pub const USER_SLOTS: u8 = 128;
const EDIT_FILE: &str = "edit.json";
const LAST_FILE: &str = "last";
/// What an empty user slot is called.
const EMPTY: &str = "Empty";

/// A sound and what it is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub name: PatchName,
    pub patch: Patch,
}

impl Loaded {
    /// A new sound.
    pub fn init() -> Self {
        Self {
            name: name_of("Init"),
            patch: Patch::DEFAULT,
        }
    }
}

/// Where the player left off.
#[derive(Debug)]
pub struct Restored {
    pub contents: Loaded,
    /// The program it came from, as bank and number from 0, if one did.
    pub program: Option<(u8, u8)>,
    /// Whether it differed from that program.
    pub edited: bool,
}

enum Job {
    Save {
        slot: u8,
        contents: Box<Loaded>,
    },
    /// The patterns of another program are the ones to keep.
    Play(Box<PatternBank>),
    Remember {
        contents: Box<Loaded>,
        program: Option<(u8, u8)>,
        edited: bool,
    },
    /// Writes a slot with patterns of its own and says how it went.
    SaveNow {
        slot: u8,
        contents: Box<Loaded>,
        patterns: Box<PatternBank>,
        done: mpsc::SyncSender<bool>,
    },
    /// Sends this sound back with the patterns that go with it.
    Dump {
        contents: Box<Loaded>,
        reply: mpsc::SyncSender<(Loaded, PatternBank)>,
    },
}

struct Files {
    dir: PathBuf,
    /// Slots written since they were last asked for.
    changes: Mutex<VecDeque<u8>>,
}

/// Selkie's programs. Clones share them.
#[derive(Clone)]
pub struct Programs {
    files: Arc<Files>,
    jobs: mpsc::Sender<Job>,
}

impl Programs {
    /// The programs in `dir`, which is made when the first one is written.
    pub fn open(dir: PathBuf) -> Self {
        let files = Arc::new(Files {
            dir,
            changes: Mutex::new(VecDeque::new()),
        });
        let (jobs, queue) = mpsc::channel::<Job>();
        let writer = Arc::clone(&files);
        let spawned = thread::Builder::new()
            .name("noctum-selkie".into())
            .stack_size(PROGRAM_STACK_BYTES)
            .spawn(move || {
                let mut patterns = Box::<PatternBank>::default();
                for job in queue {
                    match job {
                        Job::Play(next) => patterns = next,
                        Job::Dump { contents, reply } => {
                            let _ = reply.try_send((*contents, (*patterns).clone()));
                        }
                        Job::SaveNow {
                            slot,
                            contents,
                            patterns,
                            done,
                        } => {
                            let written = writer.write(&slot_file(slot), &contents, &patterns);
                            if written.is_ok() {
                                writer.changed(slot);
                            }
                            let _ = done.try_send(written.is_ok());
                        }
                        Job::Save { slot, contents } => {
                            match writer.write(&slot_file(slot), &contents, &patterns) {
                                Ok(()) => writer
                                    .changes
                                    .lock()
                                    .unwrap_or_else(|p| p.into_inner())
                                    .push_back(slot),
                                Err(error) => eprintln!(
                                    "noctum: could not store Selkie program {}: {error}",
                                    u16::from(slot) + 1
                                ),
                            }
                        }
                        Job::Remember {
                            contents,
                            program,
                            edited,
                        } => {
                            if let Err(error) =
                                writer.write_edit(&contents, &patterns, program, edited)
                            {
                                eprintln!("noctum: could not remember Selkie's patch: {error}");
                            }
                        }
                    }
                }
            });
        if let Err(error) = spawned {
            eprintln!("noctum: Selkie's programs cannot be stored: {error}");
        }
        Self { files, jobs }
    }

    /// The program in a slot, both from 0, to be played: its patterns are the
    /// ones a save keeps from now on. An empty slot is not found.
    pub fn load(&self, bank: u8, program: u8) -> io::Result<Loaded> {
        let (contents, patterns) = self.read(bank, program)?;
        self.play(patterns);
        Ok(contents)
    }

    /// The program in a slot and its patterns, without playing it.
    pub fn read(&self, bank: u8, program: u8) -> io::Result<(Loaded, PatternBank)> {
        match bank {
            FACTORY_BANK => {
                let factory = FACTORY_PATCHES
                    .get(usize::from(program))
                    .ok_or(io::ErrorKind::NotFound)?;
                let contents = Loaded {
                    name: name_of(factory.name()),
                    patch: factory.patch,
                };
                Ok((contents, PatternBank::default()))
            }
            USER_BANK if program < USER_SLOTS => self.files.read(&slot_file(program)),
            _ => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// The patterns that a save keeps from now on.
    pub fn play(&self, patterns: PatternBank) {
        let _ = self.jobs.send(Job::Play(Box::new(patterns)));
    }

    /// Writes a user slot with `patterns`, waiting until it is written.
    pub fn save_wait(&self, slot: u8, contents: Loaded, patterns: PatternBank) -> bool {
        let (done, written) = mpsc::sync_channel(1);
        let job = Job::SaveNow {
            slot,
            contents: Box::new(contents),
            patterns: Box::new(patterns),
            done,
        };
        slot < USER_SLOTS && self.jobs.send(job).is_ok() && written.recv() == Ok(true)
    }

    /// Empties a user slot. One that is empty already is no error.
    pub fn delete(&self, slot: u8) -> io::Result<()> {
        match fs::remove_file(self.files.dir.join(slot_file(slot))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => {
                self.files.changed(slot);
                Ok(())
            }
        }
    }

    /// Sends `contents` to `reply` with the patterns that go with it.
    pub fn dump(&self, contents: Loaded, reply: mpsc::SyncSender<(Loaded, PatternBank)>) {
        let job = Job::Dump {
            contents: Box::new(contents),
            reply,
        };
        let _ = self.jobs.send(job);
    }

    /// The init patch plays, which has no patterns.
    pub fn play_init(&self) {
        let _ = self.jobs.send(Job::Play(Box::default()));
    }

    /// The name of the program in a slot: `Empty` for a user slot with nothing
    /// stored, and nothing if it cannot be read.
    pub fn name(&self, bank: u8, program: u8) -> PatchName {
        match bank {
            FACTORY_BANK => FACTORY_PATCHES
                .get(usize::from(program))
                .map(|factory| name_of(factory.name()))
                .unwrap_or_default(),
            USER_BANK if program < USER_SLOTS => match self.files.read(&slot_file(program)) {
                Ok((contents, _)) => contents.name,
                Err(error) if error.kind() == io::ErrorKind::NotFound => name_of(EMPTY),
                Err(_) => PatchName::new(),
            },
            _ => PatchName::new(),
        }
    }

    /// Writes a user slot in the background. `false` if there is no such slot or
    /// nothing to write it.
    pub fn save(&self, slot: u8, contents: Loaded) -> bool {
        let job = Job::Save {
            slot,
            contents: Box::new(contents),
        };
        slot < USER_SLOTS && self.jobs.send(job).is_ok()
    }

    /// Keeps the sound that plays and its program, in the background, to come
    /// back to after a restart.
    pub fn remember(&self, contents: Loaded, program: Option<(u8, u8)>, edited: bool) {
        let job = Job::Remember {
            contents: Box::new(contents),
            program,
            edited,
        };
        let _ = self.jobs.send(job);
    }

    /// What played when the Mini was last running, or the first factory patch.
    pub fn restore(&self) -> Restored {
        if let Ok((contents, patterns)) = self.files.read(EDIT_FILE) {
            let _ = self.jobs.send(Job::Play(Box::new(patterns)));
            let (program, edited) = self.files.last();
            return Restored {
                contents,
                program,
                edited,
            };
        }
        Restored {
            contents: self
                .load(FACTORY_BANK, 0)
                .unwrap_or_else(|_| Loaded::init()),
            program: Some((FACTORY_BANK, 0)),
            edited: false,
        }
    }

    /// The next user slot written since the last call.
    pub fn next_change(&self) -> Option<u8> {
        self.files
            .changes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pop_front()
    }
}

impl Files {
    /// Tells the panel that a slot changed.
    fn changed(&self, slot: u8) {
        self.changes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(slot);
    }

    fn read(&self, name: &str) -> io::Result<(Loaded, PatternBank)> {
        let json = fs::read(self.dir.join(name))?;
        let unsupported = || io::Error::new(io::ErrorKind::InvalidData, "unsupported patch file");
        let (setup, patch_name, omissions) =
            json::from_file(serde_json::from_slice::<File>(&json)?).map_err(|_| unsupported())?;
        // One that would play only in part is not loaded, so that it is never
        // saved over.
        if omissions.any() {
            return Err(unsupported());
        }
        // The Mini plays one timbre, the first.
        let Program { patch, patterns } = setup.layer(0).program.clone();
        let contents = Loaded {
            name: name_of(&patch_name),
            patch,
        };
        Ok((contents, patterns))
    }

    fn write(&self, name: &str, contents: &Loaded, patterns: &PatternBank) -> io::Result<()> {
        let program = Program {
            patch: contents.patch,
            patterns: patterns.clone(),
        };
        let file = json::to_file(&Multi::from(program), &contents.name);
        self.write_file(&self.dir.join(name), &serde_json::to_vec_pretty(&file)?)
    }

    fn write_edit(
        &self,
        contents: &Loaded,
        patterns: &PatternBank,
        program: Option<(u8, u8)>,
        edited: bool,
    ) -> io::Result<()> {
        self.write(EDIT_FILE, contents, patterns)?;
        let marker = match program {
            Some((bank, program)) => {
                format!("{bank} {program}{}\n", if edited { " edited" } else { "" })
            }
            None => "none\n".to_string(),
        };
        self.write_file(&self.dir.join(LAST_FILE), marker.as_bytes())
    }

    /// The program that played when last kept, and whether it was edited.
    fn last(&self) -> (Option<(u8, u8)>, bool) {
        let marker = fs::read_to_string(self.dir.join(LAST_FILE)).unwrap_or_default();
        let mut words = marker.split_whitespace();
        let program = match (
            words.next().and_then(|word| word.parse().ok()),
            words.next().and_then(|word| word.parse().ok()),
        ) {
            (Some(bank), Some(program)) if bank <= USER_BANK && program < USER_SLOTS => {
                Some((bank, program))
            }
            _ => None,
        };
        (program, words.next() == Some("edited"))
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        fs::create_dir_all(&self.dir)?;
        let temporary = path.with_extension("tmp");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(temporary, path)
    }
}

fn slot_file(slot: u8) -> String {
    format!("{slot:03}.json")
}

/// `text`, cut to what a name holds.
fn name_of(text: &str) -> PatchName {
    let mut name = PatchName::new();
    for character in text.chars() {
        if name.push(character).is_err() {
            break;
        }
    }
    name
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        sync::atomic::{AtomicU32, Ordering},
        time::{Duration, Instant},
    };

    use noctum_core::sequencer::BankEdit;

    use super::*;

    /// A directory of its own, which does not exist yet.
    pub(crate) fn directory(name: &str) -> PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "noctum-selkie-{name}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    pub(crate) fn wait_for_change(programs: &Programs) -> u8 {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(slot) = programs.next_change() {
                return slot;
            }
            assert!(Instant::now() < until, "nothing was written");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_first_start_plays_the_first_factory_patch_and_writes_nothing() {
        let dir = directory("first");
        let programs = Programs::open(dir.clone());
        let restored = programs.restore();
        assert_eq!(restored.contents.patch, FACTORY_PATCHES[0].patch);
        assert_eq!(restored.program, Some((0, 0)));
        assert_eq!(programs.name(0, 1).as_str(), FACTORY_PATCHES[1].name());
        assert_eq!(programs.name(1, 3).as_str(), "Empty");
        assert!(programs.load(1, 3).is_err());
        assert!(programs.load(0, FACTORY_PATCHES.len() as u8).is_err());
        assert!(programs.load(2, 0).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn a_saved_slot_comes_back_with_its_name_and_the_desktop_reads_it() {
        let dir = directory("saved");
        let programs = Programs::open(dir.clone());
        let contents = Loaded {
            name: name_of("Rubber Bass"),
            patch: FACTORY_PATCHES[1].patch,
        };
        assert!(programs.save(5, contents.clone()));
        assert_eq!(wait_for_change(&programs), 5);
        assert_eq!(programs.load(1, 5).unwrap(), contents);
        assert_eq!(programs.name(1, 5).as_str(), "Rubber Bass");
        let json = fs::read(dir.join("005.json")).unwrap();
        let (setup, name, _) = json::from_file(serde_json::from_slice(&json).unwrap()).unwrap();
        assert_eq!(setup.layer(0).program.patch, contents.patch);
        assert_eq!(name.as_str(), "Rubber Bass");
        assert!(!programs.save(128, contents));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_patterns_of_a_file_are_kept_through_a_save() {
        let dir = directory("patterns");
        let programs = Programs::open(dir.clone());
        let mut patterns = PatternBank::default();
        assert!(patterns.apply(BankEdit::Insert { pattern: 1 }));
        let program = Program {
            patch: Patch::DEFAULT,
            patterns: patterns.clone(),
        };
        fs::create_dir_all(&dir).unwrap();
        let json = serde_json::to_vec(&json::to_file(&program.into(), "")).unwrap();
        fs::write(dir.join("000.json"), json).unwrap();

        let loaded = programs.load(1, 0).unwrap();
        assert!(programs.save(1, loaded));
        wait_for_change(&programs);
        assert_eq!(programs.files.read("001.json").unwrap().1, patterns);

        programs.play_init();
        assert!(programs.save(2, Loaded::init()));
        wait_for_change(&programs);
        assert_eq!(
            programs.files.read("002.json").unwrap().1,
            PatternBank::default()
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_plays_comes_back_after_a_restart_and_a_damaged_one_does_not() {
        let dir = directory("restart");
        let programs = Programs::open(dir.clone());
        let contents = Loaded {
            name: name_of("Edited"),
            patch: FACTORY_PATCHES[2].patch,
        };
        programs.remember(contents.clone(), Some((1, 9)), true);
        let until = Instant::now() + Duration::from_secs(5);
        while !dir.join(LAST_FILE).exists() {
            assert!(Instant::now() < until, "nothing was kept");
            thread::sleep(Duration::from_millis(5));
        }
        let restored = Programs::open(dir.clone()).restore();
        assert_eq!(restored.contents, contents);
        assert_eq!((restored.program, restored.edited), (Some((1, 9)), true));

        fs::write(dir.join(EDIT_FILE), b"{").unwrap();
        let restored = Programs::open(dir.clone()).restore();
        assert_eq!(restored.contents.patch, FACTORY_PATCHES[0].patch);
        fs::remove_dir_all(dir).unwrap();
    }
}
