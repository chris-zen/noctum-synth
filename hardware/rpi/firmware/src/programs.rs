//! The programs the Mini stores: Hesper's 8 banks of 128, one file each in
//! `/data/programs`, or the directory `NOCTUM_PROGRAMS` names.
//!
//! A program is a patch file (JSON) of the desktop app, `<bank>-<program>.json`.
//! A slot with no file holds the init patch. Reading is quick and done where
//! it is asked for; writing goes to a thread of its own, a file at a time and
//! through a temporary file, so that neither the audio nor the screen waits for
//! the card and a cut of power leaves the old program or the new one.
//!
//! Beside the programs it keeps where the player left off: the patch that
//! plays, as the edit buffer, and which program it came from, in `edit.json`
//! and `last`.
//!
//! The patterns that play may be too much for the audio thread to copy, so the
//! thread that writes has its own copy of them and follows their edits.

use std::{
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

use noctum_core::sequencer::BankEdit;
use noctum_hesper::instrument::{
    LayerId, Patch, PatchName, Program, ProgramPatterns,
    preset::json::{self, File},
};
use serde::Deserialize;

pub const BANKS: u8 = 8;
pub const PROGRAMS_PER_BANK: u8 = 128;
/// Stack of a thread that loads or saves programs: reading a patch file takes
/// more than 1 MB.
pub const PROGRAM_STACK_BYTES: usize = 8 * 1024 * 1024;
const DEFAULT_DIR: &str = "/data/programs";
const EDIT_FILE: &str = "edit.json";
const LAST_FILE: &str = "last";

/// A program that was written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Change {
    pub bank: u8,
    pub program: u8,
    /// Whether the front panel stored it, which makes it the program that plays;
    /// otherwise it came over MIDI.
    pub from_panel: bool,
}

enum Job {
    Save {
        bank: u8,
        program: u8,
        contents: Box<Program>,
        from_panel: bool,
    },
    /// Saves this patch with the patterns that play.
    SavePlaying {
        bank: u8,
        program: u8,
        patch: Box<Patch>,
    },
    /// The patterns of another program play.
    Play(Box<ProgramPatterns>),
    /// Layer A of these patterns plays on `layer`; the other layer's stay.
    PlayLayer {
        layer: LayerId,
        patterns: Box<ProgramPatterns>,
    },
    Edit {
        layer: LayerId,
        edit: BankEdit,
    },
    Remember {
        patch: Box<Patch>,
        program: Option<(u8, u8)>,
        edited: bool,
    },
    /// Frees memory that the audio thread is done with.
    Discard(Box<dyn Send>),
    /// Writes a slot and says how it went.
    SaveNow {
        bank: u8,
        program: u8,
        contents: Box<Program>,
        done: mpsc::SyncSender<bool>,
    },
    /// Sends this patch back with the patterns that play.
    Dump {
        patch: Box<Patch>,
        reply: mpsc::SyncSender<Program>,
    },
}

/// Where the player left off.
#[derive(Debug)]
pub struct Restored {
    /// What played, edits included.
    pub contents: Program,
    /// The program it came from, both from 0, if one did.
    pub program: Option<(u8, u8)>,
    /// Whether it differed from that program.
    pub edited: bool,
}

struct Files {
    dir: PathBuf,
    changes: Mutex<VecDeque<Change>>,
}

/// The stored programs. Clones share them.
#[derive(Clone)]
pub struct Programs {
    files: Arc<Files>,
    jobs: mpsc::Sender<Job>,
}

impl Programs {
    /// The programs in `NOCTUM_PROGRAMS`, or in `/data/programs`.
    pub fn from_env() -> Self {
        let dir =
            std::env::var_os("NOCTUM_PROGRAMS").map_or_else(|| DEFAULT_DIR.into(), PathBuf::from);
        Self::open(dir)
    }

    /// The programs in `dir`, which is made when the first one is written.
    pub fn open(dir: PathBuf) -> Self {
        let files = Arc::new(Files {
            dir,
            changes: Mutex::new(VecDeque::new()),
        });
        let (jobs, queue) = mpsc::channel::<Job>();
        let writer = Arc::clone(&files);
        let spawned = thread::Builder::new()
            .name("noctum-programs".into())
            .stack_size(PROGRAM_STACK_BYTES)
            .spawn(move || {
                let mut playing = Box::<ProgramPatterns>::default();
                for job in queue {
                    let (bank, program, contents, from_panel) = match job {
                        Job::Save {
                            bank,
                            program,
                            contents,
                            from_panel,
                        } => (bank, program, contents, from_panel),
                        Job::SavePlaying {
                            bank,
                            program,
                            patch,
                        } => {
                            let contents = Program {
                                patch: *patch,
                                patterns: (*playing).clone(),
                            };
                            (bank, program, Box::new(contents), true)
                        }
                        Job::Play(patterns) => {
                            playing = patterns;
                            continue;
                        }
                        Job::PlayLayer { layer, patterns } => {
                            *playing.layer_mut(layer) = patterns.layer_a;
                            continue;
                        }
                        Job::Edit { layer, edit } => {
                            playing.layer_mut(layer).apply(edit);
                            continue;
                        }
                        Job::Discard(patterns) => {
                            drop(patterns);
                            continue;
                        }
                        Job::Dump { patch, reply } => {
                            let _ = reply.try_send(Program {
                                patch: *patch,
                                patterns: (*playing).clone(),
                            });
                            continue;
                        }
                        Job::SaveNow {
                            bank,
                            program,
                            contents,
                            done,
                        } => {
                            let written = writer.write(bank, program, &contents);
                            if written.is_ok() {
                                writer.changed(bank, program);
                            }
                            let _ = done.try_send(written.is_ok());
                            continue;
                        }
                        Job::Remember {
                            patch,
                            program,
                            edited,
                        } => {
                            let contents = Program {
                                patch: *patch,
                                patterns: (*playing).clone(),
                            };
                            if let Err(error) = writer.write_edit(&contents, program, edited) {
                                eprintln!("noctum: could not remember the patch: {error}");
                            }
                            continue;
                        }
                    };
                    match writer.write(bank, program, &contents) {
                        Ok(()) => writer
                            .changes
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .push_back(Change {
                                bank,
                                program,
                                from_panel,
                            }),
                        Err(error) => eprintln!(
                            "noctum: could not store bank {} program {}: {error}",
                            bank + 1,
                            program + 1
                        ),
                    }
                }
            });
        if let Err(error) = spawned {
            eprintln!("noctum: programs cannot be stored: {error}");
        }
        Self { files, jobs }
    }

    /// Where the programs are.
    pub fn dir(&self) -> &Path {
        &self.files.dir
    }

    /// The program in a slot, both from 0. An empty slot is the init patch.
    pub fn load(&self, bank: u8, program: u8) -> io::Result<Program> {
        self.files.read(bank, program)
    }

    /// The name of the program in a slot: `Init` for a slot with nothing stored,
    /// which is what loading it gives, and empty if it cannot be read.
    pub fn name(&self, bank: u8, program: u8) -> PatchName {
        if !valid(bank, program) {
            return PatchName::new();
        }
        match self.files.read_name(&slot(bank, program)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut name = PatchName::new();
                let _ = name.push_str("Init");
                name
            }
            other => other.unwrap_or_default(),
        }
    }

    /// As [`Self::save`] for a program from outside, waiting until it is written.
    pub fn save_wait(&self, bank: u8, program: u8, contents: Program) -> bool {
        let (done, written) = mpsc::sync_channel(1);
        let job = Job::SaveNow {
            bank,
            program,
            contents: Box::new(contents),
            done,
        };
        valid(bank, program) && self.jobs.send(job).is_ok() && written.recv() == Ok(true)
    }

    /// Empties a slot. One that is empty already is no error.
    pub fn delete(&self, bank: u8, program: u8) -> io::Result<()> {
        if !valid(bank, program) {
            return Err(io::ErrorKind::NotFound.into());
        }
        match fs::remove_file(self.files.dir.join(slot(bank, program))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => {
                self.files.changed(bank, program);
                Ok(())
            }
        }
    }

    /// Whether nothing is stored in a slot.
    pub fn is_empty(&self, bank: u8, program: u8) -> bool {
        !self.files.dir.join(slot(bank, program)).exists()
    }

    /// Sends `patch` to `reply` with the patterns that play.
    pub fn dump(&self, patch: Patch, reply: mpsc::SyncSender<Program>) {
        let job = Job::Dump {
            patch: Box::new(patch),
            reply,
        };
        let _ = self.jobs.send(job);
    }

    /// Writes `contents` into a slot in the background. `false` if there is no such
    /// slot or nothing to write it.
    pub fn save(&self, bank: u8, program: u8, contents: Program, from_panel: bool) -> bool {
        if !valid(bank, program) {
            return false;
        }
        let job = Job::Save {
            bank,
            program,
            contents: Box::new(contents),
            from_panel,
        };
        self.jobs.send(job).is_ok()
    }

    /// As [`Self::save`], for the patch that plays, with its patterns.
    pub fn save_playing(&self, bank: u8, program: u8, patch: Patch) -> bool {
        if !valid(bank, program) {
            return false;
        }
        let job = Job::SavePlaying {
            bank,
            program,
            patch: Box::new(patch),
        };
        self.jobs.send(job).is_ok()
    }

    /// Tells which patterns play from now on.
    pub fn play(&self, patterns: Box<ProgramPatterns>) {
        let _ = self.jobs.send(Job::Play(patterns));
    }

    /// Tells that layer A of `patterns` plays on `layer` from now on.
    pub fn play_layer(&self, layer: LayerId, patterns: Box<ProgramPatterns>) {
        let _ = self.jobs.send(Job::PlayLayer { layer, patterns });
    }

    /// Tells that the patterns that play were edited.
    pub fn edit(&self, layer: LayerId, edit: BankEdit) {
        let _ = self.jobs.send(Job::Edit { layer, edit });
    }

    /// Keeps the patch that plays, with its patterns, and the program it came
    /// from, in the background, to come back to after a restart.
    pub fn remember(&self, patch: Patch, program: Option<(u8, u8)>, edited: bool) {
        let job = Job::Remember {
            patch: Box::new(patch),
            program,
            edited,
        };
        let _ = self.jobs.send(job);
    }

    /// Frees, in the background, memory that the audio thread is done with.
    pub fn discard<T: Send + 'static>(&self, used: Box<T>) {
        let _ = self.jobs.send(Job::Discard(used));
    }

    /// What was playing when the Mini was last running, if it was kept and is
    /// readable.
    pub fn restore(&self) -> Option<Restored> {
        let contents = self.files.read_program(EDIT_FILE).ok()?;
        let (program, edited) = self.last();
        Some(Restored {
            contents,
            program,
            edited,
        })
    }

    /// The bank of the program that played when last kept, or the first.
    pub fn last_bank(&self) -> u8 {
        self.last().0.map_or(0, |(bank, _)| bank)
    }

    /// The program that played when last kept, and whether it was edited.
    fn last(&self) -> (Option<(u8, u8)>, bool) {
        let marker = fs::read_to_string(self.files.dir.join(LAST_FILE)).unwrap_or_default();
        let mut words = marker.split_whitespace();
        let program = match (
            words.next().and_then(|word| word.parse().ok()),
            words.next().and_then(|word| word.parse().ok()),
        ) {
            (Some(bank), Some(program)) if valid(bank, program) => Some((bank, program)),
            _ => None,
        };
        (program, words.next() == Some("edited"))
    }

    /// The next program written since the last call.
    pub fn next_change(&self) -> Option<Change> {
        self.files
            .changes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pop_front()
    }
}

impl Files {
    /// Tells the panel that a slot changed, from outside it.
    fn changed(&self, bank: u8, program: u8) {
        self.changes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(Change {
                bank,
                program,
                from_panel: false,
            });
    }

    fn read(&self, bank: u8, program: u8) -> io::Result<Program> {
        if !valid(bank, program) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no such program",
            ));
        }
        match self.read_program(&slot(bank, program)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Program::from(Patch::default()))
            }
            other => other,
        }
    }

    fn read_program(&self, name: &str) -> io::Result<Program> {
        let json = fs::read(self.dir.join(name))?;
        let unsupported = || io::Error::new(io::ErrorKind::InvalidData, "unsupported patch file");
        let (program, omissions) =
            json::from_file(serde_json::from_slice::<File>(&json)?).map_err(|_| unsupported())?;
        // One that would play only in part is not loaded, so that it is never
        // saved over.
        if omissions.any() {
            return Err(unsupported());
        }
        Ok(program)
    }

    fn read_name(&self, name: &str) -> io::Result<PatchName> {
        let json = fs::read(self.dir.join(name))?;
        let [first, ..] = &serde_json::from_slice::<NamedFile>(&json)?.layers[..] else {
            return Ok(PatchName::new());
        };
        Ok(first.name.clone())
    }

    fn write(&self, bank: u8, program: u8, contents: &Program) -> io::Result<()> {
        self.write_program(&slot(bank, program), contents)
    }

    fn write_edit(
        &self,
        contents: &Program,
        program: Option<(u8, u8)>,
        edited: bool,
    ) -> io::Result<()> {
        self.write_program(EDIT_FILE, contents)?;
        let marker = match program {
            Some((bank, program)) => {
                format!("{bank} {program}{}\n", if edited { " edited" } else { "" })
            }
            None => "none\n".to_string(),
        };
        self.write_file(&self.dir.join(LAST_FILE), marker.as_bytes())
    }

    fn write_program(&self, name: &str, contents: &Program) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(&json::to_file(contents))?;
        self.write_file(&self.dir.join(name), &json)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let temporary = path.with_extension("tmp");
        write_synced(&temporary, bytes)?;
        fs::rename(temporary, path)
    }
}

/// The part of a patch file with the program's name: that of its first layer.
#[derive(Deserialize)]
struct NamedFile {
    layers: Vec<NamedLayer>,
}

#[derive(Deserialize)]
struct NamedLayer {
    name: PatchName,
}

/// The name of a slot's file.
fn slot(bank: u8, program: u8) -> String {
    format!("{bank}-{program:03}.json")
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn valid(bank: u8, program: u8) -> bool {
    bank < BANKS && program < PROGRAMS_PER_BANK
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicU32, Ordering},
        time::{Duration, Instant},
    };

    use noctum_core::ClockDivision;
    use noctum_hesper::instrument::{
        PolyLaneStep, PolyNote, PolyVelocity, SequencerType, StoredProgram,
    };

    use super::*;

    fn directory(name: &str) -> PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "noctum-programs-{name}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn named(name: &str) -> Program {
        let mut patch = Patch::default();
        patch.layer_a.name = PatchName::new();
        patch.layer_a.name.push_str(name).unwrap();
        patch.into()
    }

    fn wait_for_change(programs: &Programs) -> Change {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(change) = programs.next_change() {
                return change;
            }
            assert!(Instant::now() < until, "nothing was written");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn an_empty_slot_is_the_init_patch() {
        let dir = directory("empty");
        let programs = Programs::open(dir.clone());
        let patch = programs.load(3, 45).unwrap();
        assert_eq!(patch.layer_a.name, Patch::default().layer_a.name);
        assert_eq!(programs.name(3, 45).as_str(), "Init");
        assert!(!dir.exists(), "reading writes nothing");
    }

    #[test]
    fn a_saved_program_comes_back_with_its_name_and_tells_it_was_written() {
        let dir = directory("saved");
        let programs = Programs::open(dir.clone());
        assert!(programs.save(2, 7, named("Warm Pad"), true));
        assert_eq!(
            wait_for_change(&programs),
            Change {
                bank: 2,
                program: 7,
                from_panel: true
            }
        );
        assert_eq!(programs.name(2, 7).as_str(), "Warm Pad");
        assert_eq!(
            programs.load(2, 7).unwrap().layer_a.name.as_str(),
            "Warm Pad"
        );
        // Its neighbours were not touched.
        assert_ne!(programs.name(2, 8).as_str(), "Warm Pad");
        assert!(programs.next_change().is_none());

        // Writing over it keeps one file.
        assert!(programs.save(2, 7, named("Brass"), false));
        assert!(!wait_for_change(&programs).from_panel);
        assert_eq!(programs.name(2, 7).as_str(), "Brass");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_program_keeps_its_patterns_also_when_a_rev2_cannot_play_them() {
        let mut stored = StoredProgram::default();
        let sequence = &mut stored.sequences.layer_a;
        sequence.sequencer_type = SequencerType::Polyphonic;
        sequence.poly.steps[2].lanes[0] = PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Velocity(100),
        };
        let mut contents = stored.into_program();
        // The pattern keeps its own rate, which a Rev2 has only for both.
        let division = &mut contents.patch.layer_a.clock_divide;
        assert_ne!(*division, ClockDivision::Half);
        *division = ClockDivision::Half;

        let dir = directory("patterns");
        let programs = Programs::open(dir.clone());
        assert!(programs.save(0, 0, contents.clone(), true));
        wait_for_change(&programs);
        let loaded = programs.load(0, 0).unwrap();
        assert_eq!(loaded.patterns, contents.patterns);
        assert_eq!(loaded.patch.layer_a.clock_divide, ClockDivision::Half);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_plays_is_kept_with_its_patterns_and_their_edits() {
        let dir = directory("playing");
        let programs = Programs::open(dir.clone());
        let mut playing = named("Playing");
        let edits = [
            BankEdit::Insert { pattern: 1 },
            BankEdit::Select {
                pattern: 1,
                now: false,
            },
        ];
        programs.play(Box::new(playing.patterns.clone()));
        for edit in edits {
            assert!(playing.patterns.layer_b.apply(edit));
            programs.edit(LayerId::B, edit);
        }
        assert!(programs.save_playing(1, 2, playing.patch.clone()));
        let change = wait_for_change(&programs);
        assert!(change.from_panel);
        assert_eq!(programs.load(1, 2).unwrap().patterns, playing.patterns);

        programs.remember(playing.patch.clone(), Some((1, 2)), false);
        let restored = wait_for_restored(&programs, |restored| restored.program.is_some());
        assert_eq!(restored.contents.patterns, playing.patterns);

        // Another program has other patterns.
        programs.play(Box::default());
        assert!(programs.save_playing(1, 3, playing.patch));
        wait_for_change(&programs);
        assert_eq!(
            programs.load(1, 3).unwrap().patterns,
            ProgramPatterns::default()
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// Waits until the background thread has kept what `kept` asks of. The
    /// marker is written just after the patch.
    fn wait_for_restored(programs: &Programs, kept: impl Fn(&Restored) -> bool) -> Restored {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(restored) = programs.restore().filter(|restored| kept(restored)) {
                return restored;
            }
            assert!(Instant::now() < until, "nothing was kept");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_patch_that_plays_and_its_program_come_back_after_a_restart() {
        let dir = directory("restart");
        let programs = Programs::open(dir.clone());
        assert!(programs.restore().is_none(), "a first start has nothing");

        programs.remember(named("Edited Pad").patch, Some((3, 99)), true);
        let restored = wait_for_restored(&programs, |r| r.program.is_some());
        assert_eq!(restored.contents.layer_a.name.as_str(), "Edited Pad");
        assert_eq!((restored.program, restored.edited), (Some((3, 99)), true));

        // Another start reads the same files.
        let again = Programs::open(dir.clone()).restore().unwrap();
        assert_eq!(again.contents.layer_a.name.as_str(), "Edited Pad");

        // A patch that came over MIDI belongs to no program.
        programs.remember(named("From MIDI").patch, None, false);
        let restored = wait_for_restored(&programs, |r| {
            r.contents.layer_a.name.as_str() == "From MIDI" && r.program.is_none()
        });
        assert_eq!((restored.program, restored.edited), (None, false));
        // It is not a program of the banks.
        assert!(programs.next_change().is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_edit_buffer_is_not_restored() {
        let dir = directory("damaged-edit");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("edit.json"), b"{").unwrap();
        assert!(Programs::open(dir.clone()).restore().is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn there_are_eight_banks_of_128() {
        let programs = Programs::open(directory("range"));
        assert!(!programs.save(8, 0, Patch::default().into(), true));
        assert!(!programs.save(0, 128, Patch::default().into(), true));
        assert!(programs.load(8, 0).is_err());
        assert!(programs.load(7, 127).is_ok());
        assert!(programs.next_change().is_none());
    }

    #[test]
    fn a_damaged_file_is_an_error_with_no_name() {
        let dir = directory("damaged");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("0-000.json"), b"not a program").unwrap();
        let programs = Programs::open(dir.clone());
        assert!(programs.load(0, 0).is_err());
        assert_eq!(programs.name(0, 0).as_str(), "");
        fs::remove_dir_all(dir).unwrap();
    }
}
