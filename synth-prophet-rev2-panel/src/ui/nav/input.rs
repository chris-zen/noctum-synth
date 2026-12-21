//! What the five encoders report.

/// One thing an encoder did. Turns count detents, clockwise positive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    /// The control encoder turned.
    Turn(i8),
    /// The control encoder went down.
    Press,
    /// The control encoder came up.
    Release,
    /// The control encoder has been down for the long-press time.
    Hold,
    /// Value encoder 0 to 3 turned.
    ValueTurn(usize, i8),
    /// The same, turned fast: on a wide range each detent is worth as many
    /// steps as the last number says.
    ValueSpin(usize, i8, u8),
    ValuePress(usize),
    ValueRelease(usize),
    /// Start or stop the sequencer, from anywhere: a controller's transport
    /// button.
    Transport,
    /// A shift key went down (`true`) or came up, for a controller that has
    /// one. Holding the control encoder's push does the same for the value
    /// encoders.
    Shift(bool),
}

/// A turn of a value encoder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    /// Clockwise positive. What lists and short ranges move by.
    pub(crate) detents: i8,
    /// Steps a detent is worth on a wide range: more than 1 while spinning.
    pub(crate) gain: u8,
    /// Turned while pushed: the smallest steps there are.
    pub(crate) fine: bool,
}

impl Turn {
    /// The whole steps to move by on a wide range.
    pub(crate) fn wide_steps(self) -> i8 {
        if self.fine {
            self.detents
        } else {
            self.detents
                .saturating_mul(i8::try_from(self.gain).unwrap_or(i8::MAX))
        }
    }
}
