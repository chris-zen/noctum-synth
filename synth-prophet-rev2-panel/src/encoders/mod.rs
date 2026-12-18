//! Five EC11 encoders, from pin levels to the front panel's inputs: quadrature
//! decoding, push debouncing, acceleration and the long press.
//!
//! The pins are read by the project. A closed contact reads low, so every pin
//! needs a pull-up.

mod ec11;

use crate::{
    encoders::ec11::Ec11,
    ui::{nav::Input, widgets::COLUMNS},
};

/// The value encoders and the control encoder.
pub const ENCODERS: usize = COLUMNS + 1;
/// A, B and push of each.
pub const PINS: usize = 3 * ENCODERS;
/// How often [`Decoder::sample`] expects the pins.
pub const SAMPLE_PERIOD_MILLIS: u64 = 1;

const CONTROL: usize = COLUMNS;

/// Turns samples of the pins into [`Input`]s.
#[derive(Default)]
pub struct Decoder {
    encoders: [Ec11; ENCODERS],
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
                encoder.prime(contacts);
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

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::ui::nav::Input;

    use crate::encoders::{Decoder, PINS};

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
