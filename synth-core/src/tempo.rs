//! Tempo and the clock divisions derived from it.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// Default transport tempo used by clock-synchronized effects.
pub const DEFAULT_TEMPO_BPM: f32 = 120.0;

/// Master-clock step division relative to one quarter note.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockDivision {
    Half,
    #[default]
    Quarter,
    Eighth,
    EighthHalfSwing,
    EighthSwing,
    EighthTriplet,
    Sixteenth,
    SixteenthHalfSwing,
    SixteenthSwing,
    SixteenthTriplet,
    ThirtySecond,
    ThirtySecondTriplet,
    SixtyFourthTriplet,
}

impl ClockDivision {
    pub const ALL: [Self; 13] = [
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::EighthHalfSwing,
        Self::EighthSwing,
        Self::EighthTriplet,
        Self::Sixteenth,
        Self::SixteenthHalfSwing,
        Self::SixteenthSwing,
        Self::SixteenthTriplet,
        Self::ThirtySecond,
        Self::ThirtySecondTriplet,
        Self::SixtyFourthTriplet,
    ];

    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Half,
            2 => Self::Eighth,
            3 => Self::EighthHalfSwing,
            4 => Self::EighthSwing,
            5 => Self::EighthTriplet,
            6 => Self::Sixteenth,
            7 => Self::SixteenthHalfSwing,
            8 => Self::SixteenthSwing,
            9 => Self::SixteenthTriplet,
            10 => Self::ThirtySecond,
            11 => Self::ThirtySecondTriplet,
            12 => Self::SixtyFourthTriplet,
            _ => Self::Quarter,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Half => 0,
            Self::Quarter => 1,
            Self::Eighth => 2,
            Self::EighthHalfSwing => 3,
            Self::EighthSwing => 4,
            Self::EighthTriplet => 5,
            Self::Sixteenth => 6,
            Self::SixteenthHalfSwing => 7,
            Self::SixteenthSwing => 8,
            Self::SixteenthTriplet => 9,
            Self::ThirtySecond => 10,
            Self::ThirtySecondTriplet => 11,
            Self::SixtyFourthTriplet => 12,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Half => "1/2",
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::EighthHalfSwing => "1/8 Half",
            Self::EighthSwing => "1/8 Swing",
            Self::EighthTriplet => "1/8 Trip",
            Self::Sixteenth => "1/16",
            Self::SixteenthHalfSwing => "1/16 Half",
            Self::SixteenthSwing => "1/16 Swing",
            Self::SixteenthTriplet => "1/16 Trip",
            Self::ThirtySecond => "1/32",
            Self::ThirtySecondTriplet => "1/32 Trip",
            Self::SixtyFourthTriplet => "1/64 Trip",
        }
    }

    /// Nominal master-clock steps per quarter note. Swing changes event timing,
    /// but not the continuous LFO's average frequency.
    pub const fn steps_per_quarter(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::Quarter => 1.0,
            Self::Eighth | Self::EighthHalfSwing | Self::EighthSwing => 2.0,
            Self::EighthTriplet => 3.0,
            Self::Sixteenth | Self::SixteenthHalfSwing | Self::SixteenthSwing => 4.0,
            Self::SixteenthTriplet => 6.0,
            Self::ThirtySecond => 8.0,
            Self::ThirtySecondTriplet => 12.0,
            Self::SixtyFourthTriplet => 16.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_divisions_have_stable_indices_and_nominal_rates() {
        let expected = [
            0.5, 1.0, 2.0, 2.0, 2.0, 3.0, 4.0, 4.0, 4.0, 6.0, 8.0, 12.0, 16.0,
        ];
        for (index, division) in ClockDivision::ALL.iter().copied().enumerate() {
            assert_eq!(division.index(), index);
            assert_eq!(ClockDivision::from_index(index), division);
            assert_eq!(division.steps_per_quarter(), expected[index]);
        }
    }
}
