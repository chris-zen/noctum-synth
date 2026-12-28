//! Noctum Remote: the front panel's encoders over MIDI, for a controller to
//! stand in for them.
//!
//! The protocol is the Noctum Mini's own and sits beside the synth's: it uses
//! control changes 40 to 51, which neither Hesper nor the Prophet-08 map
//! uses, on every channel or on the one chosen. It becomes the same [`Input`]s the encoders
//! make, so a controller does exactly what the knobs do.
//!
//! | CC | Control | Value |
//! | --- | --- | --- |
//! | 40 | control encoder turn | relative |
//! | 41 to 44 | value encoder 1 to 4 turn | relative |
//! | 45 | control encoder push | 127 down, 0 up |
//! | 46 to 49 | value encoder 1 to 4 push | 127 down, 0 up |
//! | 50 | sequencer start / stop | 127 down toggles, 0 up |
//! | 51 | shift | 127 down, 0 up |
//!
//! Relative values are two's complement, as a controller's "relative" mode
//! sends them: 0 is no movement, 1 is one detent clockwise, 127 (−1) one
//! anticlockwise, 2 and 126 two, and so on. A value encoder turned by more than one
//! detent at a time spins, as a fast turn of the knob does. A push is down from
//! 64 up; a control encoder held down for [`HOLD`] is a long press.

use std::time::{Duration, Instant};

use noctum_hesper_panel::ui::nav::Input;

/// The first control change of the protocol.
pub const FIRST_CC: u8 = 40;
/// Starts or stops the sequencer, from any view.
pub const TRANSPORT: u8 = 50;
/// The shift key.
pub const SHIFT: u8 = 51;
/// The last one.
pub const LAST_CC: u8 = 51;
/// The control encoder's turn; the value encoders' follow it.
pub const CONTROL_TURN: u8 = 40;
const VALUE_TURN: u8 = 41;
/// The control encoder's push; the value encoders' follow it.
const CONTROL_PUSH: u8 = 45;
const VALUE_PUSH: u8 = 46;

/// Value encoders there are.
const VALUES: usize = 4;
/// How long the control encoder is held before it is a long press: the same as
/// a real encoder's.
pub const HOLD: Duration = Duration::from_millis(500);
/// The most a spin of a value encoder is worth per message.
const MAX_GAIN: u8 = 8;

/// Whether a control change belongs to the protocol.
pub fn is_remote(controller: u8) -> bool {
    (FIRST_CC..=LAST_CC).contains(&controller)
}

/// Turns control changes into the panel's inputs.
#[derive(Debug, Default)]
pub struct Remote {
    /// When the control encoder went down, until the long press has been sent
    /// or it came up.
    holding_since: Option<Instant>,
    control_down: bool,
    value_down: [bool; VALUES],
    transport_down: bool,
    shift_down: bool,
}

impl Remote {
    /// Takes a control change from the channel the remote listens to. `false`
    /// says it is not the protocol's, so the synth has it.
    pub fn control_change(
        &mut self,
        controller: u8,
        value: u8,
        now: Instant,
        mut emit: impl FnMut(Input),
    ) -> bool {
        match controller {
            CONTROL_TURN => {
                if let Some(delta) = relative(value) {
                    emit(Input::Turn(delta));
                }
            }
            VALUE_TURN..=44 => {
                let column = usize::from(controller - VALUE_TURN);
                if let Some(delta) = relative(value) {
                    emit(match delta.unsigned_abs().min(MAX_GAIN) {
                        1 => Input::ValueTurn(column, delta),
                        gain => Input::ValueSpin(column, delta.signum(), gain),
                    });
                }
            }
            CONTROL_PUSH => {
                let down = value >= 64;
                if down != self.control_down {
                    self.control_down = down;
                    self.holding_since = down.then_some(now);
                    emit(if down { Input::Press } else { Input::Release });
                }
            }
            VALUE_PUSH..=49 => {
                let column = usize::from(controller - VALUE_PUSH);
                let down = value >= 64;
                if down != self.value_down[column] {
                    self.value_down[column] = down;
                    emit(if down {
                        Input::ValuePress(column)
                    } else {
                        Input::ValueRelease(column)
                    });
                }
            }
            TRANSPORT => {
                let down = value >= 64;
                if down && !self.transport_down {
                    emit(Input::Transport);
                }
                self.transport_down = down;
            }
            SHIFT => {
                let down = value >= 64;
                if down != self.shift_down {
                    self.shift_down = down;
                    emit(Input::Shift(down));
                }
            }
            _ => return false,
        }
        true
    }

    /// Sends the long press once the control encoder has been down long enough:
    /// to be called often, with the time.
    pub fn tick(&mut self, now: Instant, mut emit: impl FnMut(Input)) {
        if let Some(since) = self.holding_since
            && now.duration_since(since) >= HOLD
        {
            self.holding_since = None;
            emit(Input::Hold);
        }
    }

    /// Lets go of whatever is down, for when the controller goes away or the
    /// remote is turned off: nothing stays pushed.
    pub fn release_all(&mut self, mut emit: impl FnMut(Input)) {
        self.holding_since = None;
        self.transport_down = false;
        if std::mem::take(&mut self.shift_down) {
            emit(Input::Shift(false));
        }
        if std::mem::take(&mut self.control_down) {
            emit(Input::Release);
        }
        for (column, down) in self.value_down.iter_mut().enumerate() {
            if std::mem::take(down) {
                emit(Input::ValueRelease(column));
            }
        }
    }
}

/// Detents of a relative value in two's complement over seven bits (1 is +1,
/// 127 is −1), or `None` for no movement.
fn relative(value: u8) -> Option<i8> {
    match value.min(127) {
        0 => None,
        turn @ 1..=63 => Some(turn as i8),
        turn => Some((i16::from(turn) - 128) as i8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(remote: &mut Remote, controller: u8, value: u8, at: Instant) -> (bool, Vec<Input>) {
        let mut inputs = Vec::new();
        let ours = remote.control_change(controller, value, at, |input| inputs.push(input));
        (ours, inputs)
    }

    fn inputs(remote: &mut Remote, controller: u8, value: u8) -> Vec<Input> {
        send(remote, controller, value, Instant::now()).1
    }

    #[test]
    fn the_control_encoder_turns_by_its_twos_complement_value() {
        let mut remote = Remote::default();
        assert_eq!(inputs(&mut remote, 40, 1), [Input::Turn(1)]);
        assert_eq!(inputs(&mut remote, 40, 127), [Input::Turn(-1)]);
        assert_eq!(inputs(&mut remote, 40, 3), [Input::Turn(3)]);
        assert_eq!(inputs(&mut remote, 40, 125), [Input::Turn(-3)]);
        assert_eq!(inputs(&mut remote, 40, 0), []);
    }

    #[test]
    fn the_value_encoders_turn_and_a_fast_turn_spins() {
        let mut remote = Remote::default();
        assert_eq!(inputs(&mut remote, 41, 1), [Input::ValueTurn(0, 1)]);
        assert_eq!(inputs(&mut remote, 44, 127), [Input::ValueTurn(3, -1)]);
        assert_eq!(inputs(&mut remote, 42, 5), [Input::ValueSpin(1, 1, 5)]);
        assert_eq!(inputs(&mut remote, 43, 124), [Input::ValueSpin(2, -1, 4)]);
        // The extremes are capped.
        assert_eq!(inputs(&mut remote, 41, 63), [Input::ValueSpin(0, 1, 8)]);
        assert_eq!(inputs(&mut remote, 41, 65), [Input::ValueSpin(0, -1, 8)]);
    }

    #[test]
    fn pushes_go_down_from_64_and_up_below_it() {
        let mut remote = Remote::default();
        assert_eq!(inputs(&mut remote, 45, 127), [Input::Press]);
        // A controller that repeats its button does not push twice.
        assert_eq!(inputs(&mut remote, 45, 127), []);
        assert_eq!(inputs(&mut remote, 45, 0), [Input::Release]);
        assert_eq!(inputs(&mut remote, 45, 0), []);
        assert_eq!(inputs(&mut remote, 46, 127), [Input::ValuePress(0)]);
        assert_eq!(inputs(&mut remote, 49, 64), [Input::ValuePress(3)]);
        assert_eq!(inputs(&mut remote, 46, 63), [Input::ValueRelease(0)]);
        assert_eq!(inputs(&mut remote, 49, 0), [Input::ValueRelease(3)]);
    }

    #[test]
    fn the_control_encoder_held_long_enough_is_a_long_press_once() {
        let mut remote = Remote::default();
        let start = Instant::now();
        send(&mut remote, 45, 127, start);
        let mut held = Vec::new();
        remote.tick(start + HOLD - Duration::from_millis(1), |i| held.push(i));
        assert_eq!(held, []);
        remote.tick(start + HOLD, |i| held.push(i));
        remote.tick(start + HOLD * 2, |i| held.push(i));
        assert_eq!(held, [Input::Hold]);
    }

    #[test]
    fn a_short_push_is_not_a_long_press() {
        let mut remote = Remote::default();
        let start = Instant::now();
        send(&mut remote, 45, 127, start);
        send(&mut remote, 45, 0, start + Duration::from_millis(100));
        let mut held = Vec::new();
        remote.tick(start + HOLD * 2, |i| held.push(i));
        assert_eq!(held, []);
    }

    #[test]
    fn shift_is_down_from_64_and_let_go_with_the_rest() {
        let mut remote = Remote::default();
        assert_eq!(inputs(&mut remote, 51, 127), [Input::Shift(true)]);
        assert_eq!(inputs(&mut remote, 51, 127), []);
        assert_eq!(inputs(&mut remote, 51, 0), [Input::Shift(false)]);
        inputs(&mut remote, 51, 127);
        let mut released = Vec::new();
        remote.release_all(|input| released.push(input));
        assert_eq!(released, [Input::Shift(false)]);
    }

    #[test]
    fn the_transport_toggles_on_the_way_down_only() {
        let mut remote = Remote::default();
        let now = Instant::now();
        assert_eq!(
            send(&mut remote, 50, 127, now),
            (true, vec![Input::Transport])
        );
        // Held, repeated and let go: one toggle.
        assert_eq!(send(&mut remote, 50, 127, now), (true, vec![]));
        assert_eq!(send(&mut remote, 50, 0, now), (true, vec![]));
        assert_eq!(
            send(&mut remote, 50, 127, now),
            (true, vec![Input::Transport])
        );
    }

    #[test]
    fn the_synths_control_changes_are_not_the_protocols() {
        let mut remote = Remote::default();
        for controller in (0..=127).filter(|&controller| !is_remote(controller)) {
            assert_eq!(
                send(&mut remote, controller, 100, Instant::now()),
                (false, vec![]),
                "CC {controller}"
            );
        }
        assert!(is_remote(40) && is_remote(51) && !is_remote(39) && !is_remote(52));
    }

    #[test]
    fn letting_go_releases_what_is_down() {
        let mut remote = Remote::default();
        inputs(&mut remote, 45, 127);
        inputs(&mut remote, 47, 127);
        let mut released = Vec::new();
        remote.release_all(|input| released.push(input));
        assert_eq!(released, [Input::Release, Input::ValueRelease(1)]);
        released.clear();
        remote.release_all(|input| released.push(input));
        assert_eq!(released, []);
    }
}
