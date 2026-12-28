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

/// Length of one cycle of a clock-synced LFO, in steps of a [`ClockDivision`].
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LfoSyncDivision {
    Steps32,
    Steps16,
    Steps8,
    Steps6,
    Steps4,
    Steps3,
    Steps2,
    StepsOneAndHalf,
    #[default]
    Step1,
    StepTwoThirds,
    StepOneHalf,
    StepOneThird,
    StepOneQuarter,
    StepOneSixth,
    StepOneEighth,
    StepOneSixteenth,
}

impl LfoSyncDivision {
    pub const ALL: [Self; 16] = [
        Self::Steps32,
        Self::Steps16,
        Self::Steps8,
        Self::Steps6,
        Self::Steps4,
        Self::Steps3,
        Self::Steps2,
        Self::StepsOneAndHalf,
        Self::Step1,
        Self::StepTwoThirds,
        Self::StepOneHalf,
        Self::StepOneThird,
        Self::StepOneQuarter,
        Self::StepOneSixth,
        Self::StepOneEighth,
        Self::StepOneSixteenth,
    ];

    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Steps32,
            1 => Self::Steps16,
            2 => Self::Steps8,
            3 => Self::Steps6,
            4 => Self::Steps4,
            5 => Self::Steps3,
            6 => Self::Steps2,
            7 => Self::StepsOneAndHalf,
            9 => Self::StepTwoThirds,
            10 => Self::StepOneHalf,
            11 => Self::StepOneThird,
            12 => Self::StepOneQuarter,
            13 => Self::StepOneSixth,
            14 => Self::StepOneEighth,
            15 => Self::StepOneSixteenth,
            _ => Self::Step1,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Steps32 => 0,
            Self::Steps16 => 1,
            Self::Steps8 => 2,
            Self::Steps6 => 3,
            Self::Steps4 => 4,
            Self::Steps3 => 5,
            Self::Steps2 => 6,
            Self::StepsOneAndHalf => 7,
            Self::Step1 => 8,
            Self::StepTwoThirds => 9,
            Self::StepOneHalf => 10,
            Self::StepOneThird => 11,
            Self::StepOneQuarter => 12,
            Self::StepOneSixth => 13,
            Self::StepOneEighth => 14,
            Self::StepOneSixteenth => 15,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Steps32 => "32 Steps",
            Self::Steps16 => "16 Steps",
            Self::Steps8 => "8 Steps",
            Self::Steps6 => "6 Steps",
            Self::Steps4 => "4 Steps",
            Self::Steps3 => "3 Steps",
            Self::Steps2 => "2 Steps",
            Self::StepsOneAndHalf => "1.5 Steps",
            Self::Step1 => "1 Step",
            Self::StepTwoThirds => "2/3 Step",
            Self::StepOneHalf => "1/2 Step",
            Self::StepOneThird => "1/3 Step",
            Self::StepOneQuarter => "1/4 Step",
            Self::StepOneSixth => "1/6 Step",
            Self::StepOneEighth => "1/8 Step",
            Self::StepOneSixteenth => "1/16 Step",
        }
    }

    pub const fn cycles_per_step(self) -> f32 {
        match self {
            Self::Steps32 => 1.0 / 32.0,
            Self::Steps16 => 1.0 / 16.0,
            Self::Steps8 => 1.0 / 8.0,
            Self::Steps6 => 1.0 / 6.0,
            Self::Steps4 => 1.0 / 4.0,
            Self::Steps3 => 1.0 / 3.0,
            Self::Steps2 => 1.0 / 2.0,
            Self::StepsOneAndHalf => 2.0 / 3.0,
            Self::Step1 => 1.0,
            Self::StepTwoThirds => 3.0 / 2.0,
            Self::StepOneHalf => 2.0,
            Self::StepOneThird => 3.0,
            Self::StepOneQuarter => 4.0,
            Self::StepOneSixth => 6.0,
            Self::StepOneEighth => 8.0,
            Self::StepOneSixteenth => 16.0,
        }
    }

    /// Cycles per second at a tempo from 30 to 250.
    pub fn rate_hz(self, bpm: f32, clock_division: ClockDivision) -> f32 {
        bpm.clamp(30.0, 250.0) / 60.0 * clock_division.steps_per_quarter() * self.cycles_per_step()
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

    #[test]
    fn lfo_sync_divisions_have_stable_indices_and_ratios() {
        let expected = [
            1.0 / 32.0,
            1.0 / 16.0,
            1.0 / 8.0,
            1.0 / 6.0,
            1.0 / 4.0,
            1.0 / 3.0,
            1.0 / 2.0,
            2.0 / 3.0,
            1.0,
            3.0 / 2.0,
            2.0,
            3.0,
            4.0,
            6.0,
            8.0,
            16.0,
        ];
        for (index, division) in LfoSyncDivision::ALL.iter().copied().enumerate() {
            assert_eq!(division.index(), index);
            assert_eq!(LfoSyncDivision::from_index(index), division);
            assert_eq!(division.cycles_per_step(), expected[index]);
        }
    }
}
