//! Rates, swing, and the clock that turns a tempo into positions.
//!
//! Positions are whole ticks, [`TICKS_PER_QUARTER`] to a quarter note: enough
//! for every rate, triplet, dotted note and swing setting to fall on one, so
//! that rows of different rates never drift apart.

use crate::tempo::DEFAULT_TEMPO_BPM;

pub const TICKS_PER_QUARTER: u64 = 57_600;
pub const TICKS_PER_SIXTEENTH: u64 = TICKS_PER_QUARTER / 4;
/// MIDI clock sends 24 pulses per quarter note.
const TICKS_PER_PULSE: u64 = TICKS_PER_QUARTER / 24;
/// Fractional bits of the clock's position.
const FRACTION_BITS: u32 = 24;

/// How long the steps of a row are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rate {
    pub value: NoteValue,
    pub feel: RateFeel,
}

impl Rate {
    pub const fn new(value: NoteValue, feel: RateFeel) -> Self {
        Self { value, feel }
    }

    /// Every rate, from the longest steps to the shortest.
    pub fn all() -> impl Iterator<Item = Self> {
        NoteValue::ALL.into_iter().flat_map(|value| {
            RateFeel::ALL
                .into_iter()
                .map(move |feel| Self { value, feel })
        })
    }

    /// Length of a step without swing, in ticks.
    pub const fn ticks(self) -> u64 {
        let straight = TICKS_PER_QUARTER * 4 / self.value.per_whole_note() as u64;
        match self.feel {
            RateFeel::Straight => straight,
            RateFeel::Triplet => straight * 2 / 3,
            RateFeel::Dotted => straight * 3 / 2,
        }
    }

    /// Length of a step without swing, in sixteenth notes.
    pub fn sixteenths(self) -> f32 {
        self.ticks() as f32 / TICKS_PER_SIXTEENTH as f32
    }

    /// As in `1/16`, with a `T` for triplets and a `D` for dotted notes.
    pub const fn name(self) -> &'static str {
        const NAMES: [[&str; 3]; 7] = [
            ["1/1", "1/1T", "1/1D"],
            ["1/2", "1/2T", "1/2D"],
            ["1/4", "1/4T", "1/4D"],
            ["1/8", "1/8T", "1/8D"],
            ["1/16", "1/16T", "1/16D"],
            ["1/32", "1/32T", "1/32D"],
            ["1/64", "1/64T", "1/64D"],
        ];
        NAMES[self.value as usize][self.feel as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::all().find(|rate| rate.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteValue {
    Whole,
    Half,
    Quarter,
    Eighth,
    #[default]
    Sixteenth,
    ThirtySecond,
    SixtyFourth,
}

impl NoteValue {
    pub const ALL: [Self; 7] = [
        Self::Whole,
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::Sixteenth,
        Self::ThirtySecond,
        Self::SixtyFourth,
    ];

    const fn per_whole_note(self) -> u32 {
        1 << self as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RateFeel {
    #[default]
    Straight,
    Triplet,
    Dotted,
}

impl RateFeel {
    pub const ALL: [Self; 3] = [Self::Straight, Self::Triplet, Self::Dotted];
}

/// How much of each pair of steps the first one takes: 50 % (no swing) to 75 %.
///
/// Kept in twelfths of a percent, which holds the Rev2's half swing (58 1/3 %)
/// and full swing (66 2/3 %) exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Swing(u16);

impl Swing {
    const PER_PERCENT: f32 = 12.0;
    /// A pair of steps in the unit of `Swing`.
    const PAIR: u64 = 1200;
    pub const NONE: Self = Self(0);
    pub const MAX: Self = Self(300);

    /// The nearest swing to `percent`, in range. NaN gives none.
    pub fn from_percent(percent: f32) -> Self {
        Self(libm::roundf((percent - 50.0) * Self::PER_PERCENT) as u16).bounded()
    }

    pub fn percent(self) -> f32 {
        50.0 + f32::from(self.0) / Self::PER_PERCENT
    }

    pub(super) fn bounded(self) -> Self {
        self.min(Self::MAX)
    }
}

/// Where the steps of a row fall, in ticks from the step it started with.
#[derive(Clone, Copy)]
pub(super) struct StepGrid {
    pair: u64,
    /// Length of the first step of each pair.
    long: u64,
}

impl StepGrid {
    pub fn new(rate: Rate, swing: Swing) -> Self {
        let pair = rate.ticks() * 2;
        Self {
            pair,
            long: pair * (Swing::PAIR / 2 + u64::from(swing.0)) / Swing::PAIR,
        }
    }

    /// Start of step `step`, plus `part` 256ths of its length.
    pub fn at(self, step: u32, part: u32) -> u64 {
        let pair = u64::from(step / 2) * self.pair;
        let (start, length) = if step.is_multiple_of(2) {
            (pair, self.long)
        } else {
            (pair + self.long, self.pair - self.long)
        };
        start + length * u64::from(part) / 256
    }

    /// The first step that starts at `elapsed` ticks or later.
    pub fn first_from(self, elapsed: u64) -> u32 {
        let mut step = (elapsed / self.pair) as u32 * 2;
        while self.at(step, 0) < elapsed {
            step += 1;
        }
        step
    }
}

/// The position of a sequencer that runs, in ticks since it started.
///
/// With MIDI clock, the tempo moves the position between pulses but never past
/// the next one, and a pulse moves it to where the pulse stands. The position
/// therefore follows the pulses and stops with them.
pub(super) struct TickClock {
    /// Frames per second.
    sample_rate: u64,
    /// Ticks per frame and position, with [`FRACTION_BITS`].
    increment: u64,
    position: u64,
    external: bool,
    /// MIDI clock pulses since the start. The first one marks position 0.
    pulses: u64,
    /// MIDI clock pulses to let pass before the one that marks position 0.
    pulses_to_skip: u8,
}

impl TickClock {
    pub fn new(sample_rate: f32) -> Self {
        let mut clock = Self {
            sample_rate: libm::roundf(sample_rate.max(1.0)) as u64,
            increment: 0,
            position: 0,
            external: false,
            pulses: 0,
            pulses_to_skip: 0,
        };
        clock.set_tempo_bpm(DEFAULT_TEMPO_BPM);
        clock
    }

    pub fn set_tempo_bpm(&mut self, bpm: f32) {
        // Rounded up, so that a tick which falls on a frame is reached there.
        const BPM_PARTS: f32 = 1024.0;
        let bpm = libm::roundf(bpm.clamp(30.0, 250.0) * BPM_PARTS) as u64;
        let ticks = (TICKS_PER_QUARTER / 60 * bpm) << FRACTION_BITS;
        self.increment = ticks.div_ceil(self.sample_rate * BPM_PARTS as u64);
    }

    pub fn set_external(&mut self, external: bool) {
        if external != self.external {
            self.pulses_to_skip = 0;
        }
        if external && !self.external {
            // The next pulse is the next one that the position reaches.
            self.pulses = match self.position {
                0 => 0,
                position => (position >> FRACTION_BITS) / TICKS_PER_PULSE + 1,
            };
        }
        self.external = external;
    }

    pub const fn is_external(&self) -> bool {
        self.external
    }

    pub fn midi_tick(&mut self) {
        if self.pulses_to_skip > 0 {
            self.pulses_to_skip -= 1;
        } else if self.external {
            let pulse = (self.pulses * TICKS_PER_PULSE) << FRACTION_BITS;
            self.position = self.position.max(pulse);
            self.pulses += 1;
        }
    }

    pub fn reset(&mut self) {
        self.position = 0;
        self.pulses = 0;
        self.pulses_to_skip = 0;
    }

    /// At the start, lets this many MIDI clock pulses pass before the first.
    pub fn skip_pulses(&mut self, pulses: u8) {
        if self.external && self.pulses == 0 {
            self.pulses_to_skip = pulses;
        }
    }

    /// Does not wait for the first MIDI clock pulse.
    pub fn wake(&mut self) {
        self.pulses = self.pulses.max(1);
    }

    /// Jumps ahead to `tick`.
    pub fn skip_to(&mut self, tick: u64) {
        self.position = self.position.max(tick << FRACTION_BITS);
        self.pulses = self.pulses.max(self.now() / TICKS_PER_PULSE + 1);
    }

    /// Whether the position reached `tick`. Position 0 waits for the first
    /// MIDI clock pulse.
    #[inline(always)]
    pub fn reached(&self, tick: u64) -> bool {
        self.position >= tick << FRACTION_BITS && !(self.external && self.pulses == 0)
    }

    /// The last tick reached.
    pub fn now(&self) -> u64 {
        self.position >> FRACTION_BITS
    }

    /// The first tick that no frame has played yet, between two frames.
    pub fn next_tick(&self) -> u64 {
        self.position.div_ceil(1 << FRACTION_BITS)
    }

    /// Moves on by one frame.
    #[inline(always)]
    pub fn advance(&mut self) {
        self.position += self.increment;
        if self.external {
            let next_pulse = (self.pulses * TICKS_PER_PULSE) << FRACTION_BITS;
            self.position = self.position.min(next_pulse.saturating_sub(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rate_and_swing_unit_is_a_whole_number_of_ticks() {
        for rate in Rate::all() {
            let whole = TICKS_PER_QUARTER * 4;
            let parts = u64::from(rate.value.per_whole_note());
            match rate.feel {
                RateFeel::Straight => assert_eq!(rate.ticks() * parts, whole),
                RateFeel::Triplet => assert_eq!(rate.ticks() * parts * 3, whole * 2),
                RateFeel::Dotted => assert_eq!(rate.ticks() * parts * 2, whole * 3),
            }
            assert!((rate.ticks() * 2).is_multiple_of(Swing::PAIR), "{rate:?}");
            assert_eq!(Rate::from_name(rate.name()), Some(rate));
        }
    }

    #[test]
    fn swing_moves_every_second_step_and_keeps_the_pairs() {
        let step = Rate::default().ticks();
        for (percent, second) in [
            (50.0, step),
            (200.0 / 3.0, step * 4 / 3),
            (75.0, step * 3 / 2),
        ] {
            let grid = StepGrid::new(Rate::default(), Swing::from_percent(percent));
            assert_eq!(grid.at(1, 0), second);
            assert_eq!(grid.at(2, 0), step * 2);
            assert_eq!(grid.at(3, 0), step * 2 + second);
            assert_eq!(grid.at(0, 128), second / 2);
        }
    }

    #[test]
    fn swing_survives_the_way_through_percent() {
        for units in 0..=Swing::MAX.0 {
            assert_eq!(Swing::from_percent(Swing(units).percent()), Swing(units));
        }
        assert_eq!(Swing::from_percent(f32::NAN), Swing::NONE);
        assert_eq!(Swing::from_percent(20.0), Swing::NONE);
        assert_eq!(Swing::from_percent(99.0), Swing::MAX);
    }

    #[test]
    fn the_first_step_from_a_tick_is_never_before_it() {
        let grid = StepGrid::new(Rate::default(), Swing::MAX);
        for step in 0..7 {
            let start = grid.at(step, 0);
            assert_eq!(grid.first_from(start), step);
            assert_eq!(grid.first_from(start + 1), step + 1);
        }
    }

    #[test]
    fn the_clock_keeps_time_for_an_hour() {
        let mut clock = TickClock::new(48_000.0);
        clock.set_tempo_bpm(133.0);
        // One frame at a time would take as long to say the same.
        let frames = 48_000 * 3600_u64;
        let ticks = (clock.increment as u128 * u128::from(frames)) >> FRACTION_BITS;
        let expected = 133 * 60 * TICKS_PER_QUARTER as u128;
        let ticks_per_ms = 133 * TICKS_PER_QUARTER as u128 / 60_000;
        assert!(ticks.abs_diff(expected) < ticks_per_ms);
    }

    #[test]
    fn midi_clock_holds_the_position_between_its_pulses() {
        let mut clock = TickClock::new(48_000.0);
        clock.set_external(true);
        assert!(!clock.reached(0));
        for pulse in 0..5 {
            clock.midi_tick();
            assert!(clock.reached(pulse * TICKS_PER_PULSE));
            for _ in 0..5_000 {
                clock.advance();
            }
            assert!(!clock.reached((pulse + 1) * TICKS_PER_PULSE));
        }
    }

    #[test]
    fn midi_clock_that_takes_over_waits_for_the_next_pulse() {
        let mut clock = TickClock::new(48_000.0);
        for _ in 0..1_500 {
            clock.advance();
        }
        let before = clock.now();
        assert!(before > TICKS_PER_PULSE && before < 2 * TICKS_PER_PULSE);
        clock.set_external(true);
        for _ in 0..5_000 {
            clock.advance();
        }
        assert!(!clock.reached(2 * TICKS_PER_PULSE));
        clock.midi_tick();
        assert!(clock.reached(2 * TICKS_PER_PULSE));
    }
}
