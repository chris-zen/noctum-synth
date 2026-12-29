//! Playing notes from the computer keyboard, laid out like the musical typing
//! of a DAW: `A S D F G H J K L ;` are white keys from C, `W E T Y U O P` the
//! black keys, `Z`/`X` step the octave and `C`/`V` the velocity. For a drum
//! instrument, the white keys hit its pads.
//!
//! Keys are read by position ([`egui::Event::Key::physical_key`]), so the
//! layout is the same on any keyboard language.

use std::ops::RangeInclusive;

use eframe::egui::{Event, Key, Modifiers, RawInput, ViewportId};

use crate::note_name::NoteNaming;

/// Octaves the `A` key can start in.
pub const OCTAVES: RangeInclusive<i8> = -1..=7;
/// Velocity in tenths of full scale.
pub const VELOCITY_STEPS: RangeInclusive<u8> = 1..=10;

const DEFAULT_OCTAVE: i8 = 3;
const DEFAULT_VELOCITY_STEP: u8 = 8;
/// One key per semitone, upwards from C.
const NOTE_KEYS: [Key; 17] = [
    Key::A,
    Key::W,
    Key::S,
    Key::E,
    Key::D,
    Key::F,
    Key::T,
    Key::G,
    Key::Y,
    Key::H,
    Key::U,
    Key::J,
    Key::K,
    Key::O,
    Key::L,
    Key::P,
    Key::Semicolon,
];

/// The keys of the pads, from the first.
const PAD_KEYS: [Key; 10] = [
    Key::A,
    Key::S,
    Key::D,
    Key::F,
    Key::G,
    Key::H,
    Key::J,
    Key::K,
    Key::L,
    Key::Semicolon,
];

/// A note for the host to send to its instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyboardNote {
    On { note: u8, velocity: f32 },
    Off { note: u8 },
}

/// State of the keyboard across every window of the app.
pub struct ComputerKeyboard {
    pub enabled: bool,
    /// Octave of the `A` key, one of [`OCTAVES`].
    pub octave: i8,
    /// One of [`VELOCITY_STEPS`].
    pub velocity_step: u8,
    pads: usize,
    held: Vec<HeldKey>,
}

impl ComputerKeyboard {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            octave: DEFAULT_OCTAVE,
            velocity_step: DEFAULT_VELOCITY_STEP,
            pads: 0,
            held: Vec::new(),
        }
    }

    /// From now on the keys `A S D F G H J K L ;` hit this many pads, whose number, from
    /// 0, is the note of a [`KeyboardNote`]. With 0 they play notes. Let go of what
    /// is held first.
    pub fn set_pads(&mut self, pads: usize) {
        self.pads = pads.min(PAD_KEYS.len());
    }

    pub fn plays_pads(&self) -> bool {
        self.pads > 0
    }

    /// Reads one window's input and returns the notes it starts and stops.
    ///
    /// Call it for every window (from `eframe::App::raw_input_hook`). `typing`
    /// says that this window has a text field in focus.
    pub fn handle(&mut self, input: &RawInput, typing: bool) -> Vec<KeyboardNote> {
        let window = input.viewport_id;
        let mut notes = Vec::new();
        // Key releases can go missing while the window is not focused, or
        // while Cmd is down on macOS, so drop everything this window holds.
        if !input.focused || is_shortcut(input.modifiers) {
            self.forget(window, &mut notes);
            return notes;
        }
        if !self.enabled {
            self.silence(|_| true, &mut notes);
        } else if typing {
            self.silence(|held| held.window == window, &mut notes);
        }
        let playing = self.enabled && !typing;
        for event in &input.events {
            let Event::Key {
                physical_key: Some(key),
                pressed,
                modifiers,
                ..
            } = *event
            else {
                continue;
            };
            if !pressed {
                self.key_up(window, key, &mut notes);
            } else if is_shortcut(modifiers) {
                self.forget(window, &mut notes);
            } else if !self.is_down(window, key) {
                self.key_down(window, key, playing, &mut notes);
            }
        }
        notes
    }

    /// Ends every note, for when another instrument is to play. The keys that are down
    /// stay silent until they are pressed again.
    pub fn let_go(&mut self) -> Vec<KeyboardNote> {
        let mut notes = Vec::new();
        self.silence(|_| true, &mut notes);
        notes
    }

    /// Records the press, even a silent one, so that key repeat is ignored.
    fn key_down(
        &mut self,
        window: ViewportId,
        key: Key,
        playing: bool,
        notes: &mut Vec<KeyboardNote>,
    ) {
        let mut note = None;
        if playing {
            match key {
                Key::Z | Key::X if self.plays_pads() => {}
                Key::Z => self.octave = (self.octave - 1).max(*OCTAVES.start()),
                Key::X => self.octave = (self.octave + 1).min(*OCTAVES.end()),
                Key::C => {
                    self.velocity_step = (self.velocity_step - 1).max(*VELOCITY_STEPS.start());
                }
                Key::V => {
                    self.velocity_step = (self.velocity_step + 1).min(*VELOCITY_STEPS.end());
                }
                _ => note = self.note_for(key),
            }
        }
        if let Some(note) = note
            && !self.is_sounding(note)
        {
            notes.push(KeyboardNote::On {
                note,
                velocity: velocity(self.velocity_step),
            });
        }
        self.held.push(HeldKey { window, key, note });
    }

    fn key_up(&mut self, window: ViewportId, key: Key, notes: &mut Vec<KeyboardNote>) {
        self.silence(|held| held.window == window && held.key == key, notes);
        self.held
            .retain(|held| held.window != window || held.key != key);
    }

    fn forget(&mut self, window: ViewportId, notes: &mut Vec<KeyboardNote>) {
        self.silence(|held| held.window == window, notes);
        self.held.retain(|held| held.window != window);
    }

    /// Stops the notes of the matching keys. A pitch that another key still
    /// holds keeps sounding.
    fn silence(&mut self, matches: impl Fn(&HeldKey) -> bool, notes: &mut Vec<KeyboardNote>) {
        for index in 0..self.held.len() {
            if matches(&self.held[index])
                && let Some(note) = self.held[index].note.take()
                && !self.is_sounding(note)
            {
                notes.push(KeyboardNote::Off { note });
            }
        }
    }

    fn note_for(&self, key: Key) -> Option<u8> {
        if self.plays_pads() {
            let mut keys = PAD_KEYS[..self.pads].iter();
            return keys.position(|pad| *pad == key).map(|pad| pad as u8);
        }
        let semitone = NOTE_KEYS.iter().position(|candidate| *candidate == key)?;
        let octaves_up = i32::from(self.octave) - NoteNaming::Keyboard.first_octave();
        u8::try_from(octaves_up * 12 + semitone as i32)
            .ok()
            .filter(|note| *note <= 127)
    }

    fn is_down(&self, window: ViewportId, key: Key) -> bool {
        self.held
            .iter()
            .any(|held| held.window == window && held.key == key)
    }

    fn is_sounding(&self, note: u8) -> bool {
        self.held.iter().any(|held| held.note == Some(note))
    }
}

struct HeldKey {
    window: ViewportId,
    key: Key,
    /// Note this key started, until it is stopped.
    note: Option<u8>,
}

/// Velocity of a step, from 0.0 to 1.0.
pub fn velocity(step: u8) -> f32 {
    f32::from(step) / f32::from(*VELOCITY_STEPS.end())
}

fn is_shortcut(modifiers: Modifiers) -> bool {
    modifiers.ctrl || modifiers.alt || modifiers.command || modifiers.mac_cmd
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Key, Modifiers, RawInput, ViewportId};

    use crate::computer_keyboard::{ComputerKeyboard, DEFAULT_OCTAVE, KeyboardNote, OCTAVES};

    #[test]
    fn keys_play_semitones_up_from_middle_c() {
        let mut keyboard = ComputerKeyboard::new(true);
        for (key, note) in [(Key::A, 60), (Key::W, 61), (Key::Semicolon, 76)] {
            assert_eq!(keyboard.handle(&press(key), false), [on(note)]);
            assert_eq!(keyboard.handle(&release(key), false), [off(note)]);
        }
    }

    #[test]
    fn key_repeat_is_ignored() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::A), false);

        assert_eq!(keyboard.handle(&press(Key::A), false), []);
    }

    #[test]
    fn the_white_keys_hit_pads() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.set_pads(8);
        for (key, pad) in [(Key::A, 0), (Key::S, 1), (Key::K, 7)] {
            let on = KeyboardNote::On {
                note: pad,
                velocity: 0.8,
            };
            assert_eq!(keyboard.handle(&press(key), false), [on]);
            let off = KeyboardNote::Off { note: pad };
            assert_eq!(keyboard.handle(&release(key), false), [off]);
        }
        for key in [Key::W, Key::L, Key::X] {
            assert_eq!(keyboard.handle(&press(key), false), []);
        }
        assert_eq!(keyboard.octave, DEFAULT_OCTAVE);
    }

    #[test]
    fn release_stops_the_note_the_key_started_after_an_octave_change() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::A), false);
        keyboard.handle(&press(Key::X), false);

        assert_eq!(keyboard.octave, 4);
        assert_eq!(keyboard.handle(&release(Key::A), false), [off(60)]);
    }

    #[test]
    fn a_pitch_two_keys_hold_stops_with_the_last_one() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::K), false);
        keyboard.handle(&press(Key::X), false);

        assert_eq!(keyboard.handle(&press(Key::A), false), []);
        assert_eq!(keyboard.handle(&release(Key::K), false), []);
        assert_eq!(keyboard.handle(&release(Key::A), false), [off(72)]);
    }

    #[test]
    fn octave_and_velocity_stay_in_range() {
        let mut keyboard = ComputerKeyboard::new(true);
        for _ in 0..20 {
            for key in [Key::Z, Key::C] {
                keyboard.handle(&press(key), false);
                keyboard.handle(&release(key), false);
            }
        }
        assert_eq!(keyboard.octave, *OCTAVES.start());
        assert_eq!(
            keyboard.handle(&press(Key::A), false),
            [KeyboardNote::On {
                note: 12,
                velocity: 0.1
            }]
        );
    }

    #[test]
    fn disabled_keyboard_plays_nothing_and_releases_what_it_held() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::A), false);
        keyboard.enabled = false;

        assert_eq!(keyboard.handle(&idle(), false), [off(60)]);
        assert_eq!(keyboard.handle(&press(Key::S), false), []);
        assert_eq!(keyboard.handle(&press(Key::X), false), []);
        assert_eq!(keyboard.octave, 3);
    }

    #[test]
    fn typing_releases_notes_and_its_keys_stay_silent() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::A), false);

        assert_eq!(keyboard.handle(&idle(), true), [off(60)]);
        assert_eq!(keyboard.handle(&press(Key::S), true), []);
        // Still held when the field loses focus: repeat must not start it.
        assert_eq!(keyboard.handle(&press(Key::S), false), []);
    }

    #[test]
    fn modifier_releases_notes_and_blocks_shortcuts() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::A), false);
        let command = RawInput {
            modifiers: Modifiers::COMMAND,
            ..press(Key::S)
        };

        assert_eq!(keyboard.handle(&command, false), [off(60)]);
        // The release of `A` may never have arrived; it must play again.
        assert_eq!(keyboard.handle(&press(Key::A), false), [on(60)]);
    }

    #[test]
    fn focus_loss_releases_only_that_window() {
        let mut keyboard = ComputerKeyboard::new(true);
        keyboard.handle(&press(Key::A), false);
        let other_window = RawInput {
            viewport_id: ViewportId::from_hash_of("other"),
            focused: false,
            ..idle()
        };
        assert_eq!(keyboard.handle(&other_window, false), []);

        let unfocused = RawInput {
            focused: false,
            ..idle()
        };
        assert_eq!(keyboard.handle(&unfocused, false), [off(60)]);
    }

    fn idle() -> RawInput {
        RawInput {
            focused: true,
            ..RawInput::default()
        }
    }

    fn press(key: Key) -> RawInput {
        key_input(key, true)
    }

    fn release(key: Key) -> RawInput {
        key_input(key, false)
    }

    fn key_input(key: Key, pressed: bool) -> RawInput {
        RawInput {
            events: vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..idle()
        }
    }

    fn on(note: u8) -> KeyboardNote {
        KeyboardNote::On {
            note,
            velocity: 0.8,
        }
    }

    fn off(note: u8) -> KeyboardNote {
        KeyboardNote::Off { note }
    }
}
