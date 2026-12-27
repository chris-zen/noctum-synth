//! Loads the programs that MIDI Bank Select and Program Change messages choose.
//!
//! The MIDI callback only passes the choice on. A thread of its own reads the
//! library, so that notes are not held up, and of the changes that came
//! meanwhile it loads only the last one for each target.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use synth_core::midi::MidiChannel;
use synth_desktop_core::library::LibraryPath;
use synth_prophet::rev2::{
    MultiMode, Program,
    midi::{ProgramChange, ProgramChanges, ProgramTarget},
};

use crate::{
    engine::{MidiProgram, SynthEngineControl},
    patch_store::{self, REV2_FACTORY_BANKS},
};

/// The bank of an input before its first Bank Select.
const FIRST_BANK: u8 = 0;

/// Whether `message` takes part in choosing a program: Bank Select, as CC 0 or
/// CC 32, or Program Change.
pub fn chooses_program(message: &[u8]) -> bool {
    matches!(message, [0xb0..=0xbf, 0 | 32, _] | [0xc0..=0xcf, _])
}

/// The programs of the library, as one input asks for them.
pub struct ProgramInput {
    changes: ProgramChanges,
    loader: Sender<ProgramChange>,
    folder: Arc<Path>,
}

impl ProgramInput {
    /// `loader` loads from the library in the Rev2's `folder` too.
    pub fn new(loader: Sender<ProgramChange>, folder: Arc<Path>) -> Self {
        Self {
            changes: ProgramChanges::new(FIRST_BANK),
            loader,
            folder,
        }
    }

    /// The program in a factory slot, which counts from 1.
    pub fn factory_slot(&self, bank: u8, program: u8) -> Option<Program> {
        let (_, program) = patch_store::read_factory_slot(&self.folder, bank, program).ok()?;
        Some(program)
    }

    /// Takes a message that [`chooses_program`].
    pub fn receive(&mut self, message: &[u8], multi_mode: Option<MultiMode>) {
        match *message {
            [status @ 0xb0..=0xbf, controller, value] => {
                let channel = MidiChannel::from_index(status);
                self.changes
                    .bank_select(multi_mode, channel, controller, value);
            }
            [status @ 0xc0..=0xcf, program] => {
                let channel = MidiChannel::from_index(status);
                if let Some(change) = self.changes.program_change(multi_mode, channel, program) {
                    // The loader ends only with the app.
                    let _ = self.loader.send(change);
                }
            }
            _ => {}
        }
    }
}

/// Starts the thread that loads the programs sent to it from the library in the
/// Rev2's `folder`. It ends when nothing can send to it any more.
pub fn start_loader(control: SynthEngineControl, folder: PathBuf) -> Sender<ProgramChange> {
    let (sender, changes) = channel();
    let started = thread::Builder::new()
        .name("midi-programs".to_owned())
        .spawn(move || {
            run_loader(&changes, &control, |change| read_program(&folder, change));
        });
    if let Err(error) = started {
        eprintln!("MIDI Program Change is off, its thread did not start: {error}");
    }
    sender
}

fn run_loader(
    changes: &Receiver<ProgramChange>,
    control: &SynthEngineControl,
    read: impl Fn(ProgramChange) -> Result<(LibraryPath, Program), String>,
) {
    while let Ok(first) = changes.recv() {
        let waiting: Vec<_> = std::iter::once(first).chain(changes.try_iter()).collect();
        let mut loads = Vec::new();
        // From the last one back, as a slot without a program changes nothing.
        for change in waiting.into_iter().rev() {
            if loads
                .iter()
                .any(|later: &MidiProgram| replaces(later.target, change.target))
            {
                continue;
            }
            match read(change) {
                Ok((path, program)) => loads.push(MidiProgram {
                    target: change.target,
                    path,
                    program,
                }),
                Err(error) => control.report_midi_program_error(error),
            }
        }
        for load in loads.into_iter().rev() {
            control.load_midi_program(load);
        }
    }
}

/// Whether nothing is left of a load into `earlier` after one into `later`.
fn replaces(later: ProgramTarget, earlier: ProgramTarget) -> bool {
    later == ProgramTarget::Whole || later == earlier
}

/// The library has no user banks, so banks 0 to 3, which are a Rev2's user
/// banks, are its factory banks too, like 4 to 7.
fn read_program(folder: &Path, change: ProgramChange) -> Result<(LibraryPath, Program), String> {
    let bank = change.bank % REV2_FACTORY_BANKS + 1;
    patch_store::read_factory_slot(folder, bank, change.program + 1)
        .map_err(|error| format!("MIDI Program Change: {error}"))
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::mpsc::channel};

    use synth_core::{
        midi::{MidiChannel, clock::MidiClockMode},
        sequencer::{PatternEdit, RowSettings},
    };
    use synth_desktop_core::{
        library::LibraryPath,
        midi::{MidiInputEntry, MidiInputFlags, SharedMidiClockMode},
    };
    use synth_prophet::rev2::{
        LayerId, LayerMode, MultiMode, Patch, Program,
        midi::{ControllerDecoder, ProgramChange, ProgramTarget},
    };

    use crate::{
        engine::{AudioCommand, MidiUiUpdate, SynthEngineBridge, create_synth_engine_bridge},
        midi::{
            handle_message,
            program_change::{ProgramInput, run_loader},
        },
    };

    const LAYER_A: ProgramTarget = ProgramTarget::Layer(LayerId::A);
    const LAYER_B: ProgramTarget = ProgramTarget::Layer(LayerId::B);

    #[test]
    fn bank_select_and_program_change_choose_a_whole_program() {
        let chosen = receive(
            &MidiInputEntry::new("in"),
            None,
            &[
                &[0xc0, 4],
                &[0xb0, 32, 2],
                &[0xc0, 5],
                &[0xb0, 0, 6],
                &[0xc3, 6],
            ],
        );
        let whole = |bank, program| change(bank, program, ProgramTarget::Whole);
        assert_eq!(chosen, [whole(0, 4), whole(2, 5), whole(6, 6)]);
    }

    #[test]
    fn only_the_channel_of_the_input_is_heard() {
        let mut entry = MidiInputEntry::new("in");
        entry.channel = Some(1);
        let messages: &[&[u8]] = &[&[0xb0, 32, 3], &[0xc0, 5], &[0xc1, 6]];
        assert_eq!(
            receive(&entry, None, messages),
            [change(0, 6, ProgramTarget::Whole)]
        );
    }

    #[test]
    fn in_multi_mode_each_channel_has_its_bank_and_its_layer() {
        let base = MultiMode::new(MidiChannel::from_index(3));
        let messages: &[&[u8]] = &[
            &[0xb3, 32, 1],
            &[0xb4, 32, 2],
            &[0xc3, 10],
            &[0xc4, 11],
            &[0xc5, 12],
        ];
        assert_eq!(
            receive(&MidiInputEntry::new("in"), Some(base), messages),
            [change(1, 10, LAYER_A), change(2, 11, LAYER_B)]
        );
    }

    #[test]
    fn the_patches_switch_allows_program_change_without_control() {
        let mut entry = MidiInputEntry::new("in");
        entry.control = false;
        assert_eq!(receive(&entry, None, &[&[0xc0, 1]]).len(), 1);
        entry.control = true;
        entry.patches = false;
        assert!(receive(&entry, None, &[&[0xc0, 1]]).is_empty());
    }

    #[test]
    fn a_burst_loads_the_last_program_of_each_target() {
        let (_, shown) = load(&[
            change(0, 1, ProgramTarget::Whole),
            change(0, 2, LAYER_A),
            change(0, 3, ProgramTarget::Whole),
            change(0, 4, LAYER_B),
            change(0, 5, LAYER_A),
            change(0, 6, LAYER_B),
        ]);
        let loaded: Vec<_> = shown.iter().filter_map(loaded_slot).collect();
        assert_eq!(
            loaded,
            [
                (ProgramTarget::Whole, "3".to_owned()),
                (LAYER_A, "5".to_owned()),
                (LAYER_B, "6".to_owned())
            ]
        );
    }

    #[test]
    fn an_empty_slot_is_reported_and_leaves_the_program_before_it() {
        let (bridge, shown) = load(&[
            change(0, 7, ProgramTarget::Whole),
            change(0, EMPTY_SLOT, ProgramTarget::Whole),
        ]);
        assert!(matches!(&shown[0], MidiUiUpdate::ProgramChangeFailed(error) if error == "empty"));
        assert_eq!(
            loaded_slot(&shown[1]),
            Some((ProgramTarget::Whole, "7".to_owned()))
        );
        assert_eq!(cached_mode(&bridge), LayerMode::Split);

        let (bridge, shown) = load(&[change(0, EMPTY_SLOT, LAYER_A)]);
        assert_eq!(shown.len(), 1);
        assert_eq!(cached_mode(&bridge), LayerMode::Normal);
    }

    #[test]
    fn a_layer_load_leaves_the_other_layer_in_what_the_output_knows() {
        let (bridge, _) = load(&[change(0, 9, LAYER_B)]);
        let known = bridge.control.midi_output().cached_program().unwrap();
        let before = Patch::default();
        assert_eq!(known.mode, before.mode);
        assert!((known.layer_a.filter.resonance - before.layer_a.filter.resonance).abs() < 0.01);
        assert!((known.layer_b.filter.resonance - 0.9).abs() < 0.01);
    }

    #[test]
    fn a_layer_program_reaches_the_audio_thread_without_the_other_layers_patterns() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        run(&bridge, &[change(0, 9, LAYER_B)]);
        let Ok(AudioCommand::LayerProgram(LayerId::B, patch, patterns)) = audio.control.0.pop()
        else {
            panic!("one layer is loaded");
        };
        assert_eq!(patch.filter.resonance, 0.9);
        assert!(patterns.layer_a.has_rows());
        assert!(!patterns.layer_b.has_rows());
        assert!(audio.control.0.pop().is_err());
    }

    const EMPTY_SLOT: u8 = 100;

    fn change(bank: u8, program: u8, target: ProgramTarget) -> ProgramChange {
        ProgramChange {
            bank,
            program,
            target,
        }
    }

    /// What an input asks the loader for on these messages. None of them may
    /// reach the engine in another way.
    fn receive(
        entry: &MidiInputEntry,
        multi_mode: Option<MultiMode>,
        messages: &[&[u8]],
    ) -> Vec<ProgramChange> {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        bridge.control.set_multi_mode(multi_mode);
        audio.control.drain(drop);
        let (sender, changes) = channel();
        let mut programs = ProgramInput::new(sender, Path::new("").into());
        for message in messages {
            handle_message(
                &MidiInputFlags::from_entry(entry, false),
                0,
                message,
                &entry.port,
                &bridge.control,
                &mut ControllerDecoder::default(),
                &mut programs,
                &bridge.control.midi_output(),
                &SharedMidiClockMode::new(MidiClockMode::Off),
            );
        }
        assert!(audio.control.0.pop().is_err());
        changes.try_iter().collect()
    }

    /// Has the loader take `changes` at once, and returns what the UI is told.
    fn load(changes: &[ProgramChange]) -> (SynthEngineBridge, Vec<MidiUiUpdate>) {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        run(&bridge, changes);
        let mut shown = Vec::new();
        bridge
            .view
            .drain_midi_ui_updates(|update| shown.push(update));
        (bridge, shown)
    }

    fn run(bridge: &SynthEngineBridge, changes: &[ProgramChange]) {
        let output = bridge.control.midi_output();
        output.send_program(&Program::default());
        let (sender, receiver) = channel();
        for &change in changes {
            sender.send(change).unwrap();
        }
        drop(sender);
        run_loader(&receiver, &bridge.control, |change| {
            if change.program == EMPTY_SLOT {
                return Err("empty".to_owned());
            }
            let path = LibraryPath::parse(&change.program.to_string()).unwrap();
            Ok((path, stored_program(change.program)))
        });
    }

    /// A split program, with rows on both layers, that tells its slot.
    fn stored_program(slot: u8) -> Program {
        let mut program = Program::from(Patch {
            mode: LayerMode::Split,
            ..Patch::default()
        });
        program.layer_a.filter.resonance = f32::from(slot) / 10.0;
        for layer in [LayerId::A, LayerId::B] {
            let pattern = program.patterns.layer_mut(layer).selected_mut();
            pattern.apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            });
        }
        program
    }

    fn loaded_slot(update: &MidiUiUpdate) -> Option<(ProgramTarget, String)> {
        match update {
            MidiUiUpdate::ProgramChange(loaded) => Some((loaded.target, loaded.path.to_string())),
            _ => None,
        }
    }

    fn cached_mode(bridge: &SynthEngineBridge) -> LayerMode {
        bridge.control.midi_output().cached_program().unwrap().mode
    }
}
