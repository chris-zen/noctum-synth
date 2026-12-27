//! The engine with what the firmware adds to it: programs by number and a MIDI
//! clock that is followed while it comes.

use synth_chimera::{GlobalParam, SynthEngine, midi::RESET};
use synth_core::{ControlMessage, midi::clock::MidiRealtimeEvent};

use crate::chimera::{
    clock::ClockWatch,
    program::{Program, Programs},
    queue::{Event, EventQueue},
};

/// Frames of a block, stereo and interleaved.
pub const BLOCK_SAMPLES: usize = 2 * synth_chimera::CONTROL_PERIOD;

pub struct Player<'a, Memory> {
    engine: SynthEngine<Memory>,
    clock: ClockWatch,
    programs: &'a Programs<'a>,
    /// The one that the sound was made from.
    program: Program,
}

impl<'a, Memory: AsMut<[f32]>> Player<'a, Memory> {
    /// Starts with `program`.
    pub fn new(engine: SynthEngine<Memory>, programs: &'a Programs<'a>, program: Program) -> Self {
        let mut player = Self {
            engine,
            clock: ClockWatch::default(),
            programs,
            program,
        };
        player.load(program);
        player
    }

    /// Applies one of the queued events, and more of them while there `is_time`.
    /// Returns how many. A program change waits to be the first of its block,
    /// since it takes long itself.
    pub fn take_events(&mut self, events: &EventQueue, is_time: impl Fn() -> bool) -> u32 {
        let mut count = 0;
        while count == 0 || (is_time() && !events.is_program_next()) {
            let Some(event) = events.try_receive() else {
                break;
            };
            self.apply(event);
            count += 1;
        }
        count
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Program(program) => {
                if self.load(program) {
                    self.programs.choose(program);
                }
            }
            Event::Save(slot) => self.programs.save(slot, self.engine.patch(), self.program),
            Event::LetGo => {
                self.engine.all_notes_off();
                for message in RESET {
                    self.engine.handle_control(message);
                }
            }
            Event::Control(message) => {
                if let ControlMessage::MidiRealtime(MidiRealtimeEvent::TimingClock { .. }) = message
                    && let Some(mode) = self.clock.tick()
                {
                    self.engine.handle_control(GlobalParam::MidiClockMode(mode));
                }
                self.engine.handle_control(message);
            }
        }
    }

    /// Returns whether there is such a program.
    fn load(&mut self, program: Program) -> bool {
        let Some(patch) = self.programs.patch(program) else {
            return false;
        };
        self.engine.apply_patch(&patch);
        self.program = program;
        true
    }

    pub fn render(&mut self, block: &mut [f32; BLOCK_SAMPLES]) {
        if let Some(mode) = self.clock.advance() {
            self.engine.handle_control(GlobalParam::MidiClockMode(mode));
        }
        self.engine.process_interleaved(block, 2);
    }

    pub const fn engine(&self) -> &SynthEngine<Memory> {
        &self.engine
    }
}

#[cfg(test)]
mod tests {
    use std::{boxed::Box, vec::Vec};

    use synth_chimera::{FACTORY_PATCHES, delay_memory_len};

    use crate::chimera::{midi::MidiReader, storage::SLOTS};

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const BLOCKS_PER_SECOND: usize = 1_500;
    /// "Arp/String Run".
    const ARP_PROGRAM: u8 = 18;

    #[test]
    fn a_program_change_plays_that_factory_patch() {
        let mut player = player();
        assert_eq!(player.engine().patch(), &FACTORY_PATCHES[0].patch);
        send(&mut player, &[0xc0, 7]);
        assert_eq!(player.engine().patch(), &FACTORY_PATCHES[7].patch);
        // There is none of this number.
        send(&mut player, &[0xc0, 127]);
        assert_eq!(player.engine().patch(), &FACTORY_PATCHES[7].patch);
    }

    #[test]
    fn a_save_takes_the_sound_as_the_events_before_it_made_it() {
        let mut player = player();
        send(&mut player, &[0xc0, 7]);
        send(&mut player, &[0xb0, 70, 127]);
        let edited = *player.engine().patch();
        assert_ne!(edited, FACTORY_PATCHES[7].patch);
        assert!(player.programs.ask_for_save(|| true));
        player.apply(Event::Save(12));
        send(&mut player, &[0xb0, 70, 0]);
        send(&mut player, &[0xc0, 0]);

        let saved = Program::User(12);
        assert_eq!(player.programs.patch(saved), Some(edited));
        let name = player.programs.name(Program::Factory(7));
        assert_eq!(player.programs.name(saved), name);
    }

    /// The flash is far slower than the messages come.
    #[test]
    fn a_slot_plays_what_was_just_saved_to_it() {
        let mut player = player();
        for value in [127, 0] {
            send(&mut player, &[0xc0, 7]);
            send(&mut player, &[0xb0, 70, value]);
            let edited = *player.engine().patch();
            assert!(player.programs.ask_for_save(|| true));
            player.apply(Event::Save(5));
            send(&mut player, &[0xc0, 0]);
            player.apply(Event::Program(Program::User(5)));
            assert_eq!(player.engine().patch(), &edited);
            let chosen = player.programs.chosen.try_take();
            assert_eq!(chosen, Some(Program::User(5)));
        }
    }

    #[test]
    fn only_programs_that_are_played_are_remembered() {
        let mut player = player();
        // Not the one at start, since it would be written to the flash.
        assert_eq!(player.programs.chosen.try_take(), None);
        player.apply(Event::Program(Program::User(3)));
        send(&mut player, &[0xc0, FACTORY_PATCHES.len() as u8]);
        assert_eq!(player.programs.chosen.try_take(), None);
        send(&mut player, &[0xc0, 3]);
        let chosen = player.programs.chosen.try_take();
        assert_eq!(chosen, Some(Program::Factory(3)));
    }

    #[test]
    fn a_program_change_is_the_first_event_of_its_block() {
        let note = Event::Control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let program = Event::Program(Program::Factory(7));
        let queue = EventQueue::new();
        for event in [note, note, program, note, program, program] {
            queue.send(event);
        }
        let mut player = player();
        let counts = [2, 2, 1, 1, 0].map(|_| player.take_events(&queue, || true));
        assert_eq!(counts, [2, 2, 1, 1, 0]);
    }

    #[test]
    fn a_block_without_time_takes_one_event() {
        let queue = EventQueue::new();
        for program in [1, 2] {
            queue.send(Event::Program(Program::Factory(program)));
            queue.send(Event::LetGo);
        }
        let mut player = player();
        for _ in 0..4 {
            assert_eq!(player.take_events(&queue, || false), 1);
        }
        assert_eq!(player.take_events(&queue, || false), 0);
    }

    #[test]
    fn letting_go_ends_a_note_that_the_pedal_holds() {
        let mut player = player();
        send(&mut player, &[0xb0, 64, 127]);
        send(&mut player, &[0x90, 48, 127]);
        send(&mut player, &[0xe0, 0, 0]);
        assert!(render(&mut player, BLOCKS_PER_SECOND / 4) > 0.01);
        player.apply(Event::LetGo);
        render(&mut player, 10 * BLOCKS_PER_SECOND);
        assert!(!player.engine().is_sounding());
    }

    #[test]
    fn all_sound_off_silences_the_next_block() {
        let mut player = player();
        send(&mut player, &[0xb0, 64, 127]);
        send(&mut player, &[0x90, 48, 127]);
        render(&mut player, 100);
        send(&mut player, &[0xb0, 120, 0]);
        assert_eq!(render(&mut player, 100), 0.0);
    }

    #[test]
    fn the_tempo_is_that_of_midi_clock_while_it_comes() {
        let mut player = player();
        send(&mut player, &[0xc0, ARP_PROGRAM]);
        let own_tempo = player.engine().tempo_bpm();
        // 150 beats per minute are a tick every 25 blocks.
        assert!((own_tempo - 150.0).abs() > 5.0);
        for tick in 0..200 {
            tick_clock(&mut player, tick);
            render(&mut player, 25);
        }
        assert!((player.engine().tempo_bpm() - 150.0).abs() < 0.5);

        render(&mut player, BLOCKS_PER_SECOND);
        assert_eq!(player.engine().tempo_bpm(), own_tempo);
    }

    #[test]
    fn an_arpeggio_plays_without_a_clock_and_when_one_has_stopped() {
        let mut player = player();
        send(&mut player, &[0xc0, ARP_PROGRAM]);
        send(&mut player, &[0x90, 48, 127]);
        for with_clock in [false, true, false] {
            for tick in 0..60 {
                if with_clock {
                    tick_clock(&mut player, tick);
                }
                render(&mut player, 25);
            }
            // The steps go on: this is not the ring of the last one.
            render(&mut player, BLOCKS_PER_SECOND);
            assert!(render(&mut player, BLOCKS_PER_SECOND) > 0.05);
        }
    }

    fn player() -> Player<'static, Vec<f32>> {
        let memory = std::vec![0.0; delay_memory_len(SAMPLE_RATE)];
        let engine = SynthEngine::new(SAMPLE_RATE, memory).unwrap();
        let user = Box::leak(Box::new([const { None }; SLOTS]));
        let programs = Box::leak(Box::new(Programs::new(user)));
        Player::new(engine, programs, Program::Factory(0))
    }

    fn send(player: &mut Player<Vec<f32>>, message: &[u8]) {
        MidiReader::default().read(message, 0, |event| player.apply(event));
    }

    /// One of the ticks of 150 beats per minute.
    fn tick_clock(player: &mut Player<Vec<f32>>, number: u64) {
        MidiReader::default().read(&[0xf8], number * 16_667, |event| player.apply(event));
    }

    /// The highest peak of `blocks` blocks.
    fn render(player: &mut Player<Vec<f32>>, blocks: usize) -> f32 {
        let mut block = [0.0; BLOCK_SAMPLES];
        (0..blocks).fold(0.0, |peak, _| {
            player.render(&mut block);
            block
                .iter()
                .fold(peak, |peak: f32, sample| peak.max(sample.abs()))
        })
    }
}
