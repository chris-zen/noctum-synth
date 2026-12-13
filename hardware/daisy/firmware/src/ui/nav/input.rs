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
    ValuePress(usize),
    ValueRelease(usize),
}
