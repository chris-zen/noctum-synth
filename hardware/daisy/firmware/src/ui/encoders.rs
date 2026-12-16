//! The five EC11 encoders: quadrature decoding and push debouncing.
//!
//! Every pin has its internal pull-up and is pulled to ground by the encoder, so
//! unconnected pins read high and report nothing.
//!
//! | Encoder | A | B | Push |
//! | --- | --- | --- | --- |
//! | Value 1 to 4 | D15, D18, D21, D24 | D16, D19, D22, D25 | D17, D20, D23, D26 |
//! | Control | D27 | D28 | D0 |

#[cfg(all(target_arch = "arm", feature = "screen"))]
use embassy_stm32::gpio;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
#[cfg(all(target_arch = "arm", feature = "screen"))]
use embassy_time::{Duration, Ticker};

use crate::ui::{nav::Input, widgets::COLUMNS};

/// The value encoders and the control encoder.
pub const ENCODERS: usize = COLUMNS + 1;
/// A, B and push of each.
pub const PINS: usize = 3 * ENCODERS;
/// How often [`Decoder::sample`] expects the pins.
pub const SAMPLE_PERIOD_MILLIS: u64 = 1;

const CONTROL: usize = COLUMNS;
/// Samples a push contact must stay changed before it counts.
const DEBOUNCE_SAMPLES: u8 = 5;
/// Samples the control encoder is down before it counts as held.
const HOLD_SAMPLES: u16 = 500;
/// Both contacts open: where an EC11 rests between detents.
const DETENT: u8 = 0b11;
/// Quarter steps that must have been seen for a detent to count.
const DETENT_TRAVEL: i8 = 2;
/// A value encoder is spun when a detent follows the last one, the same way,
/// within this many samples; the faster, the more steps it is worth.
const SPIN_GAINS: [(u16, u8); 2] = [(25, 5), (60, 2)];

/// What the encoders did and the screen has not read yet.
pub type InputQueue = Channel<CriticalSectionRawMutex, Input, 32>;

/// Turns samples of the pins into [`Input`]s.
#[derive(Default)]
pub struct Decoder {
    encoders: [Encoder; ENCODERS],
    started: bool,
}

impl Decoder {
    /// Takes the level of every pin, `true` when high: A, B and push of value
    /// encoders 1 to 4, then of the control encoder.
    pub fn sample(&mut self, levels: [bool; PINS], mut emit: impl FnMut(Input)) {
        let (pins, _) = levels.as_chunks::<3>();
        for (index, (encoder, &[a, b, push])) in self.encoders.iter_mut().zip(pins).enumerate() {
            let contacts = u8::from(a) << 1 | u8::from(b);
            if !self.started {
                encoder.contacts = contacts;
            }
            if let Some(detent) = encoder.turn(contacts) {
                emit(if index == CONTROL {
                    Input::Turn(detent)
                } else {
                    match encoder.gain(detent) {
                        1 => Input::ValueTurn(index, detent),
                        gain => Input::ValueSpin(index, detent, gain),
                    }
                });
            }
            if let Some(down) = encoder.push(!push) {
                emit(match (index == CONTROL, down) {
                    (true, true) => Input::Press,
                    (true, false) => Input::Release,
                    (false, true) => Input::ValuePress(index),
                    (false, false) => Input::ValueRelease(index),
                });
            }
            if index == CONTROL && encoder.held() {
                emit(Input::Hold);
            }
        }
        self.started = true;
    }
}

/// Samples the pins, which are in the order [`Decoder::sample`] takes them. Run
/// it above the screen task, so that drawing never loses a step.
#[cfg(all(target_arch = "arm", feature = "screen"))]
#[embassy_executor::task]
pub async fn run_task(pins: [gpio::Input<'static>; PINS], inputs: &'static InputQueue) -> ! {
    let mut decoder = Decoder::default();
    let mut ticker = Ticker::every(Duration::from_millis(SAMPLE_PERIOD_MILLIS));
    loop {
        ticker.next().await;
        let levels = core::array::from_fn(|n| pins[n].is_high());
        // A screen that has fallen this far behind may lose a step.
        decoder.sample(levels, |input| {
            let _ = inputs.try_send(input);
        });
    }
}

#[derive(Default)]
struct Encoder {
    /// A in bit 1, B in bit 0.
    contacts: u8,
    /// Quarter steps since the last detent, clockwise positive.
    travel: i8,
    /// The last detent, and the samples since it.
    last_detent: i8,
    since_detent: u16,
    down: bool,
    /// Samples in a row that disagree with `down`.
    changing: u8,
    held_samples: u16,
}

impl Encoder {
    /// One detent, if these contacts complete it. A leads B clockwise.
    fn turn(&mut self, contacts: u8) -> Option<i8> {
        self.since_detent = self.since_detent.saturating_add(1);
        let step = match (self.contacts, contacts) {
            (0b11, 0b01) | (0b01, 0b00) | (0b00, 0b10) | (0b10, 0b11) => 1,
            (0b11, 0b10) | (0b10, 0b00) | (0b00, 0b01) | (0b01, 0b11) => -1,
            _ => 0,
        };
        let moved = contacts != self.contacts;
        self.contacts = contacts;
        self.travel = self.travel.saturating_add(step);
        if !moved || contacts != DETENT {
            return None;
        }
        let travel = core::mem::take(&mut self.travel);
        (travel.abs() >= DETENT_TRAVEL).then(|| travel.signum())
    }

    /// The steps `detent`, just completed, is worth.
    fn gain(&mut self, detent: i8) -> u8 {
        let since = core::mem::take(&mut self.since_detent);
        if core::mem::replace(&mut self.last_detent, detent) != detent {
            return 1;
        }
        SPIN_GAINS
            .iter()
            .find(|&&(within, _)| since <= within)
            .map_or(1, |&(_, gain)| gain)
    }

    /// The new state of the push, once it has settled.
    fn push(&mut self, down: bool) -> Option<bool> {
        if down == self.down {
            self.changing = 0;
            return None;
        }
        self.changing += 1;
        if self.changing < DEBOUNCE_SAMPLES {
            return None;
        }
        self.changing = 0;
        self.down = down;
        self.held_samples = 0;
        Some(down)
    }

    /// Whether the push has just been down for the long-press time.
    fn held(&mut self) -> bool {
        if !self.down || self.held_samples >= HOLD_SAMPLES {
            return false;
        }
        self.held_samples += 1;
        self.held_samples == HOLD_SAMPLES
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::ui::{
        encoders::{Decoder, PINS},
        nav::Input,
    };

    const REST: [bool; PINS] = [true; PINS];
    const CLOCKWISE: [(bool, bool); 4] =
        [(false, true), (false, false), (true, false), (true, true)];

    #[test]
    fn a_detent_is_reported_once_in_either_direction() {
        let mut decoder = Decoder::default();
        assert_eq!(run(&mut decoder, REST, 3), []);
        assert_eq!(turn(&mut decoder, 0, CLOCKWISE), [Input::ValueTurn(0, 1)]);
        assert_eq!(turn(&mut decoder, 4, CLOCKWISE), [Input::Turn(1)]);

        let mut anticlockwise = CLOCKWISE;
        anticlockwise[..3].reverse();
        assert_eq!(
            turn(&mut decoder, 3, anticlockwise),
            [Input::ValueTurn(3, -1)]
        );
    }

    #[test]
    fn bounce_and_half_turns_report_nothing() {
        let mut decoder = Decoder::default();
        run(&mut decoder, REST, 1);
        // A chatters as it closes, then the knob goes back.
        let half = [(false, true), (true, true), (false, true), (true, true)];
        assert_eq!(turn(&mut decoder, 0, half), []);
        // And a full detent afterwards still counts once.
        assert_eq!(turn(&mut decoder, 0, CLOCKWISE), [Input::ValueTurn(0, 1)]);
    }

    #[test]
    fn a_missed_quarter_step_still_counts() {
        let mut decoder = Decoder::default();
        run(&mut decoder, REST, 1);
        let fast = [(false, true), (false, false), (false, false), (true, true)];
        assert_eq!(turn(&mut decoder, 1, fast), [Input::ValueTurn(1, 1)]);
    }

    #[test]
    fn a_push_is_debounced_and_only_the_control_encoder_holds() {
        let mut decoder = Decoder::default();
        run(&mut decoder, REST, 1);
        let value = pushed(1);
        assert_eq!(run(&mut decoder, value, 4), []);
        assert_eq!(run(&mut decoder, REST, 1), []);
        assert_eq!(run(&mut decoder, value, 900), [Input::ValuePress(1)]);
        assert_eq!(run(&mut decoder, REST, 5), [Input::ValueRelease(1)]);

        let control = pushed(4);
        assert_eq!(run(&mut decoder, control, 400), [Input::Press]);
        assert_eq!(run(&mut decoder, control, 400), [Input::Hold]);
        assert_eq!(run(&mut decoder, REST, 5), [Input::Release]);
    }

    #[test]
    fn contacts_closed_at_start_report_nothing() {
        let mut levels = REST;
        levels[0] = false;
        let mut decoder = Decoder::default();
        assert_eq!(run(&mut decoder, levels, 10), []);
    }

    #[test]
    fn a_value_encoder_speeds_up_when_spun() {
        let mut decoder = Decoder::default();
        run(&mut decoder, REST, 1);
        let spin = |decoder: &mut Decoder, rest| {
            run(decoder, REST, rest);
            turn(decoder, 0, CLOCKWISE)
        };
        assert_eq!(spin(&mut decoder, 200), [Input::ValueTurn(0, 1)]);
        assert_eq!(spin(&mut decoder, 200), [Input::ValueTurn(0, 1)]);
        assert_eq!(spin(&mut decoder, 40), [Input::ValueSpin(0, 1, 2)]);
        assert_eq!(spin(&mut decoder, 10), [Input::ValueSpin(0, 1, 5)]);
        // Turning back starts slow again.
        let back = core::array::from_fn(|n| {
            let (a, b) = CLOCKWISE[n];
            (b, a)
        });
        assert_eq!(turn(&mut decoder, 0, back), [Input::ValueTurn(0, -1)]);
        // The control encoder never speeds up.
        turn(&mut decoder, 4, CLOCKWISE);
        assert_eq!(turn(&mut decoder, 4, CLOCKWISE), [Input::Turn(1)]);
    }

    fn pushed(encoder: usize) -> [bool; PINS] {
        let mut levels = REST;
        levels[3 * encoder + 2] = false;
        levels
    }

    fn run(decoder: &mut Decoder, levels: [bool; PINS], samples: usize) -> Vec<Input> {
        let mut inputs = Vec::new();
        for _ in 0..samples {
            decoder.sample(levels, |input| inputs.push(input));
        }
        inputs
    }

    fn turn(decoder: &mut Decoder, encoder: usize, contacts: [(bool, bool); 4]) -> Vec<Input> {
        let mut inputs = Vec::new();
        for (a, b) in contacts {
            let mut levels = REST;
            levels[3 * encoder] = a;
            levels[3 * encoder + 1] = b;
            inputs.extend(run(decoder, levels, 2));
        }
        inputs
    }
}
