//! One EC11: quadrature decoding, push debouncing, acceleration and the long
//! press, from samples of its three pins. It knows nothing of the panel, so it
//! can move out of this crate.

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

/// The decoding state of one encoder and its push.
#[derive(Default)]
pub(super) struct Ec11 {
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

impl Ec11 {
    /// Takes `contacts` as where the encoder rests, so that closed contacts at
    /// start are not a turn.
    pub(super) fn prime(&mut self, contacts: u8) {
        self.contacts = contacts;
    }

    /// One detent, if these contacts complete it. A leads B clockwise.
    pub(super) fn turn(&mut self, contacts: u8) -> Option<i8> {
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
    pub(super) fn gain(&mut self, detent: i8) -> u8 {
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
    pub(super) fn push(&mut self, down: bool) -> Option<bool> {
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
    pub(super) fn held(&mut self) -> bool {
        if !self.down || self.held_samples >= HOLD_SAMPLES {
            return false;
        }
        self.held_samples += 1;
        self.held_samples == HOLD_SAMPLES
    }
}
