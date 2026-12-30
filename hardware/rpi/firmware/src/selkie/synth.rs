//! Selkie's engine as the audio thread drives it. It is built once and lives
//! for the whole run, so that taking it up allocates nothing.

use std::sync::mpsc::SyncSender;

use noctum_core::{
    ControlMessage,
    jobs::{JobRunner, PhasedEngine},
    sequencer::PatternBank,
};
use noctum_selkie::{GlobalParam, delay_memory_len, midi::RESET};
use noctum_selkie_panel::{Feed, PatchMirror, UiStatus};

use crate::selkie::{Command, Programs, programs::Loaded, programs::USER_BANK};

type Engine = noctum_selkie::Synth<Box<[f32]>, Box<PatternBank>>;

pub struct Synth {
    engine: Box<Engine>,
    feed: Feed,
    programs: Programs,
    /// What the sound that plays is called.
    name: noctum_selkie::PatchName,
}

impl Synth {
    pub fn new(sample_rate: f32, programs: Programs) -> Result<Self, String> {
        let memory = vec![0.0; delay_memory_len(sample_rate)].into_boxed_slice();
        let engine = Engine::with_patterns(sample_rate, memory)
            .map_err(|error| format!("Selkie engine init: {error}"))?;
        Ok(Self {
            engine: Box::new(engine),
            feed: Feed::default(),
            programs,
            name: Loaded::init().name,
        })
    }

    /// Plays what played last. Returns its program and whether it was edited.
    pub fn restore(&mut self) -> (Option<(u8, u8)>, bool) {
        let restored = self.programs.restore();
        self.load(&restored.contents);
        (restored.program, restored.edited)
    }

    /// Carries out a command, and says whether the sound or its program changed.
    pub fn apply(&mut self, command: Command, status: &UiStatus) -> bool {
        match command {
            Command::Control(message) => {
                self.feed.observe(message, status);
                self.engine.handle_control(message);
                matches!(
                    message,
                    ControlMessage::SetParam { .. }
                        | ControlMessage::SetModulation { .. }
                        | ControlMessage::SetModulationSource { .. }
                        | ControlMessage::SetModulationDestination { .. }
                        | ControlMessage::SetModulationAmount { .. }
                )
            }
            Command::Program {
                bank,
                program,
                contents,
            } => {
                self.load(&contents);
                status.set_program(bank, program);
                true
            }
            Command::Save { slot } => {
                // What plays now becomes that program, as stored.
                if !self.programs.save(slot, self.contents()) {
                    return false;
                }
                status.set_program(USER_BANK, slot);
                true
            }
            Command::Init => {
                self.load(&Loaded::init());
                status.clear_program();
                true
            }
            Command::Edit(contents) => {
                self.load(&contents);
                status.clear_program();
                true
            }
        }
    }

    /// The sound that plays, with its name.
    pub fn contents(&self) -> Loaded {
        Loaded {
            name: self.name.clone(),
            patch: *self.engine.patch(),
        }
    }

    /// Sends back the sound that plays, with its patterns.
    pub fn dump(&self, reply: SyncSender<(Loaded, PatternBank)>) {
        self.programs.dump(self.contents(), reply);
    }

    /// Takes over from another instrument.
    pub fn take_up(&mut self, volume: f32) {
        self.engine
            .handle_control(GlobalParam::MasterVolume(volume));
        self.feed.program_changed();
    }

    /// Ends all that sounds or is held, for another instrument to play. The
    /// output must be silent: this cuts it off.
    pub fn let_go(&mut self) {
        self.engine.all_sound_off();
        for message in RESET {
            self.engine.handle_control(message);
        }
    }

    /// Renders the voices on `runner`.
    pub fn render(&mut self, output: &mut [f32], channels: usize, runner: &mut impl JobRunner) {
        self.engine
            .process_interleaved_with_jobs(output, channels, runner);
    }

    /// Tells the front panel what the engine just did.
    pub fn report(&mut self, mirror: &PatchMirror, status: &UiStatus) {
        let voices = self.engine.active_voice_count();
        status.set_voices(voices);
        status.set_voice_mask(u32::from(voices > 0));
        self.feed.publish(
            mirror,
            status,
            self.engine.patch(),
            self.engine.midi_clock_mode(),
            self.engine.sequencer_running(),
        );
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    fn load(&mut self, contents: &Loaded) {
        self.engine.apply_patch(&contents.patch);
        self.name.clone_from(&contents.name);
        self.feed.program_changed();
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::{ControlMessage, jobs::SerialJobs};
    use noctum_selkie::FACTORY_PATCHES;

    use super::*;
    use crate::selkie::programs::tests::{directory, wait_for_change};

    const RATE: f32 = 48_000.0;

    #[test]
    fn letting_go_leaves_nothing_held_and_the_sound_as_it_was() {
        let mut synth = Synth::new(RATE, Programs::open(directory("synth"))).unwrap();
        let status = UiStatus::new();
        synth.restore();
        for message in [
            ControlMessage::SustainPedal { pressed: true },
            ControlMessage::NoteOn {
                note: 48,
                velocity: 1.0,
            },
        ] {
            synth.apply(Command::Control(message), &status);
        }
        let patch = *synth.engine().patch();
        assert!(peak(&mut synth, 20) > 0.01);
        synth.let_go();
        assert!(!synth.engine().is_sounding());
        assert_eq!(peak(&mut synth, 200), 0.0);
        assert_eq!(*synth.engine().patch(), patch);
        // The pedal is up: a new note ends with its key.
        for message in [
            ControlMessage::NoteOn {
                note: 50,
                velocity: 1.0,
            },
            ControlMessage::NoteOff { note: 50 },
        ] {
            synth.apply(Command::Control(message), &status);
        }
        assert_eq!(synth.engine().held_note(), None);
    }

    #[test]
    fn a_save_is_named_after_the_program_that_plays() {
        let programs = Programs::open(directory("synth-save"));
        let mut synth = Synth::new(RATE, programs.clone()).unwrap();
        let status = UiStatus::new();
        let contents = programs.load(0, 7).unwrap();
        synth.apply(
            Command::Program {
                bank: 0,
                program: 7,
                contents,
            },
            &status,
        );
        assert_eq!(status.program().program, Some((0, 7)));
        assert!(synth.apply(Command::Save { slot: 2 }, &status));
        assert_eq!(status.program().program, Some((1, 2)));
        assert_eq!(wait_for_change(&programs), 2);
        assert_eq!(programs.name(1, 2).as_str(), FACTORY_PATCHES[7].name());

        synth.apply(Command::Init, &status);
        assert_eq!(status.program().program, None);
        assert_eq!(synth.contents(), Loaded::init());
    }

    fn peak(synth: &mut Synth, blocks: usize) -> f32 {
        let mut output = [0.0; 1024];
        (0..blocks).fold(0.0, |peak, _| {
            synth.render(&mut output, 2, &mut SerialJobs);
            output
                .iter()
                .fold(peak, |peak: f32, sample| peak.max(sample.abs()))
        })
    }
}
