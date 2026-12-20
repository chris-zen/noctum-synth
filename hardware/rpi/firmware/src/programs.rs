//! The programs the Mini stores: the Rev2's 8 banks of 128, one file each in
//! `/data/programs`, or the directory `NOCTUM_PROGRAMS` names.
//!
//! A program is the patch record the Daisy keeps in flash. A slot with no file
//! holds the init patch, as an erased one does there. Reading is quick and done
//! where it is asked for; writing goes to a thread of its own, a file at a time
//! and through a temporary file, so that neither the audio nor the screen waits
//! for the card and a cut of power leaves the old program or the new one.
//!
//! Beside the programs it keeps where the player left off: the patch that
//! plays, as the edit buffer, and which program it came from, in `edit.patch`
//! and `last`.

use std::{
	collections::VecDeque,
	fs, io,
	path::{Path, PathBuf},
	sync::{Arc, Mutex, mpsc},
	thread,
};

use synth_prophet::rev2::{
	Patch, PatchName,
	patch_storage::{PATCH_RECORD_SIZE, PatchRecord},
};

pub const BANKS: u8 = 8;
pub const PROGRAMS_PER_BANK: u8 = 128;
const DEFAULT_DIR: &str = "/data/programs";
const EDIT_FILE: &str = "edit.patch";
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
		patch: Box<Patch>,
		from_panel: bool,
	},
	Remember {
		patch: Box<Patch>,
		program: Option<(u8, u8)>,
		edited: bool,
	},
}

/// Where the player left off.
#[derive(Debug)]
pub struct Restored {
	/// What played, edits included.
	pub patch: Patch,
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
			.spawn(move || {
				for job in queue {
					let (bank, program, patch, from_panel) = match job {
						Job::Save {
							bank,
							program,
							patch,
							from_panel,
						} => (bank, program, patch, from_panel),
						Job::Remember {
							patch,
							program,
							edited,
						} => {
							if let Err(error) = writer.write_edit(&patch, program, edited) {
								eprintln!("noctum: could not remember the patch: {error}");
							}
							continue;
						}
					};
					match writer.write(bank, program, &patch) {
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

	/// The program in a slot, both from 0. An empty slot is the init patch.
	pub fn load(&self, bank: u8, program: u8) -> io::Result<Patch> {
		self.files.read(bank, program)
	}

	/// The name of the program in a slot: `Init` for a slot with nothing stored,
	/// which is what loading it gives, and empty if it cannot be read.
	pub fn name(&self, bank: u8, program: u8) -> PatchName {
		if valid(bank, program) && !self.files.path(bank, program).exists() {
			let mut name = PatchName::new();
			let _ = name.push_str("Init");
			return name;
		}
		self.load(bank, program)
			.map(|patch| patch.layer_a.name)
			.unwrap_or_default()
	}

	/// Writes `patch` into a slot in the background. `false` if there is no such
	/// slot or nothing to write it.
	pub fn save(&self, bank: u8, program: u8, patch: Patch, from_panel: bool) -> bool {
		if !valid(bank, program) {
			return false;
		}
		let job = Job::Save {
			bank,
			program,
			patch: Box::new(patch),
			from_panel,
		};
		self.jobs.send(job).is_ok()
	}

	/// Keeps what plays, and the program it came from, in the background, to
	/// come back to after a restart.
	pub fn remember(&self, patch: Patch, program: Option<(u8, u8)>, edited: bool) {
		let job = Job::Remember {
			patch: Box::new(patch),
			program,
			edited,
		};
		let _ = self.jobs.send(job);
	}

	/// What was playing when the Mini was last running, if it was kept and is
	/// readable.
	pub fn restore(&self) -> Option<Restored> {
		let patch = self
			.files
			.read_record(&self.files.dir.join(EDIT_FILE))
			.ok()?;
		let marker = fs::read_to_string(self.files.dir.join(LAST_FILE)).unwrap_or_default();
		let mut words = marker.split_whitespace();
		let program = match (
			words.next().and_then(|word| word.parse().ok()),
			words.next().and_then(|word| word.parse().ok()),
		) {
			(Some(bank), Some(program)) if valid(bank, program) => Some((bank, program)),
			_ => None,
		};
		Some(Restored {
			patch,
			program,
			edited: words.next() == Some("edited"),
		})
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
	fn path(&self, bank: u8, program: u8) -> PathBuf {
		self.dir.join(format!("{bank}-{program:03}.patch"))
	}

	fn read(&self, bank: u8, program: u8) -> io::Result<Patch> {
		if !valid(bank, program) {
			return Err(io::Error::new(
				io::ErrorKind::InvalidInput,
				"no such program",
			));
		}
		match self.read_record(&self.path(bank, program)) {
			Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Patch::default()),
			other => other,
		}
	}

	fn read_record(&self, path: &Path) -> io::Result<Patch> {
		let bytes = fs::read(path)?;
		let record: &[u8; PATCH_RECORD_SIZE] = bytes.as_slice().try_into().map_err(|_| {
			io::Error::new(
				io::ErrorKind::InvalidData,
				"program file has the wrong size",
			)
		})?;
		PatchRecord::decode(record)
			.map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}")))
	}

	fn write(&self, bank: u8, program: u8, patch: &Patch) -> io::Result<()> {
		self.write_file(&self.path(bank, program), &encode(patch)?)
	}

	fn write_edit(&self, patch: &Patch, program: Option<(u8, u8)>, edited: bool) -> io::Result<()> {
		self.write_file(&self.dir.join(EDIT_FILE), &encode(patch)?)?;
		let marker = match program {
			Some((bank, program)) => {
				format!("{bank} {program}{}\n", if edited { " edited" } else { "" })
			}
			None => "none\n".to_string(),
		};
		self.write_file(&self.dir.join(LAST_FILE), marker.as_bytes())
	}

	fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
		fs::create_dir_all(&self.dir)?;
		let temporary = path.with_extension("tmp");
		write_synced(&temporary, bytes)?;
		fs::rename(temporary, path)
	}
}

fn encode(patch: &Patch) -> io::Result<[u8; PATCH_RECORD_SIZE]> {
	let mut record = [0u8; PATCH_RECORD_SIZE];
	PatchRecord::encode(patch, &mut record)
		.map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, format!("{error:?}")))?;
	Ok(record)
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

	use super::*;

	fn directory(name: &str) -> PathBuf {
		static COUNT: AtomicU32 = AtomicU32::new(0);
		std::env::temp_dir().join(format!(
			"noctum-programs-{name}-{}-{}",
			std::process::id(),
			COUNT.fetch_add(1, Ordering::Relaxed)
		))
	}

	fn named(name: &str) -> Patch {
		let mut patch = Patch::default();
		patch.layer_a.name = PatchName::new();
		patch.layer_a.name.push_str(name).unwrap();
		patch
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

	/// Waits until the background thread has kept the patch that plays.
	fn wait_for_restored(programs: &Programs) -> Restored {
		let until = Instant::now() + Duration::from_secs(5);
		loop {
			if let Some(restored) = programs.restore() {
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

		programs.remember(named("Edited Pad"), Some((3, 99)), true);
		let restored = wait_for_restored(&programs);
		assert_eq!(restored.patch.layer_a.name.as_str(), "Edited Pad");
		assert_eq!((restored.program, restored.edited), (Some((3, 99)), true));

		// Another start reads the same files.
		let again = Programs::open(dir.clone()).restore().unwrap();
		assert_eq!(again.patch.layer_a.name.as_str(), "Edited Pad");

		// A patch that came over MIDI belongs to no program.
		programs.remember(named("From MIDI"), None, false);
		let until = Instant::now() + Duration::from_secs(5);
		let restored = loop {
			let restored = programs.restore().unwrap();
			if restored.patch.layer_a.name.as_str() == "From MIDI" {
				break restored;
			}
			assert!(Instant::now() < until, "nothing was kept");
			thread::sleep(Duration::from_millis(5));
		};
		assert_eq!((restored.program, restored.edited), (None, false));
		// It is not a program of the banks.
		assert!(programs.next_change().is_none());
		fs::remove_dir_all(dir).unwrap();
	}

	#[test]
	fn a_damaged_edit_buffer_is_not_restored() {
		let dir = directory("damaged-edit");
		fs::create_dir_all(&dir).unwrap();
		fs::write(dir.join("edit.patch"), b"short").unwrap();
		assert!(Programs::open(dir.clone()).restore().is_none());
		fs::remove_dir_all(dir).unwrap();
	}

	#[test]
	fn there_are_eight_banks_of_128() {
		let programs = Programs::open(directory("range"));
		assert!(!programs.save(8, 0, Patch::default(), true));
		assert!(!programs.save(0, 128, Patch::default(), true));
		assert!(programs.load(8, 0).is_err());
		assert!(programs.load(7, 127).is_ok());
		assert!(programs.next_change().is_none());
	}

	#[test]
	fn a_damaged_file_is_an_error_with_no_name() {
		let dir = directory("damaged");
		fs::create_dir_all(&dir).unwrap();
		fs::write(dir.join("0-000.patch"), b"not a program").unwrap();
		let programs = Programs::open(dir.clone());
		assert!(programs.load(0, 0).is_err());
		assert_eq!(programs.name(0, 0).as_str(), "");
		fs::remove_dir_all(dir).unwrap();
	}
}
