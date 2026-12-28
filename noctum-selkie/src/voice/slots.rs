//! Changing an engine while it sounds.

use noctum_core::dsp::effects::equal_power_gains;
use noctum_placement::audio_rate;

use crate::voice::MAX_RUN;

const FADE_SECONDS: f32 = 0.03;
/// How much sooner than a fade a struck engine is at full level, if it was
/// fading in.
const RISE_SPEED: f32 = 10.0;

/// How an engine that replaces another starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entrance {
    /// Fades in and plays the same note as the one that fades out.
    CrossFade,
    /// Is heard in full at once, for a note that starts with it. The other one
    /// is left alone to fade out with the note before.
    Struck,
}

/// Two engines: the one that plays and, during a change, the one it replaces,
/// which fades out.
///
/// An engine stays in its slot for life, so a slot can have memory of its own.
// The engines go last: they are large, and what every sample reads stays close
// to the start, within reach of a short instruction.
#[repr(C)]
pub(super) struct Slots<E> {
    playing: usize,
    entrance: Entrance,
    /// How far the change has come, from 0 to 1.
    progress: f32,
    step: f32,
    /// Level of an engine that was struck.
    struck_gain: f32,
    engines: [E; 2],
}

impl<E> Slots<E> {
    /// `other` is never heard.
    pub(super) fn new(sample_rate: f32, playing: E, other: E) -> Self {
        Self {
            engines: [playing, other],
            playing: 0,
            entrance: Entrance::CrossFade,
            progress: 1.0,
            step: 1.0 / (FADE_SECONDS * sample_rate),
            struck_gain: 1.0,
        }
    }

    pub(super) const fn playing(&self) -> &E {
        &self.engines[self.playing]
    }

    pub(super) const fn playing_mut(&mut self) -> &mut E {
        &mut self.engines[self.playing]
    }

    /// Calls `f` for both engines, heard or not.
    pub(super) fn for_both(&mut self, f: impl FnMut(&mut E)) {
        self.engines.iter_mut().for_each(f);
    }

    pub(super) fn is_fading(&self) -> bool {
        self.progress < 1.0
    }

    /// Starts a change to `engine`. During another change that one ends at
    /// once, which cuts the engine that still fades out.
    pub(super) fn change_to(&mut self, engine: E, entrance: Entrance) {
        self.playing = 1 - self.playing;
        self.engines[self.playing] = engine;
        self.entrance = entrance;
        self.progress = 0.0;
        self.struck_gain = 1.0;
    }

    /// Starts a note on the engine that plays. If it was fading in, it rises
    /// quickly instead, and the other one is left alone.
    pub(super) fn strike(&mut self) {
        if self.is_fading() && self.entrance == Entrance::CrossFade {
            self.entrance = Entrance::Struck;
            self.struck_gain = equal_power_gains(self.progress).1;
        }
    }

    /// Puts `engine` in place of the one that plays, for a voice that is
    /// silent.
    pub(super) fn replace(&mut self, engine: E) {
        self.engines[self.playing] = engine;
        self.progress = 1.0;
    }

    /// Ends a change at once.
    pub(super) fn finish(&mut self) {
        self.progress = 1.0;
    }

    /// Calls `f` for each engine that plays the current note.
    pub(super) fn for_each(&mut self, mut f: impl FnMut(&mut E)) {
        let both = self.is_fading() && self.entrance == Entrance::CrossFade;
        for (slot, engine) in self.engines.iter_mut().enumerate() {
            if both || slot == self.playing {
                f(engine);
            }
        }
    }

    /// Moves a change on by `samples`, at most [`MAX_RUN`], and returns how loud
    /// each engine is in them.
    #[audio_rate]
    pub(super) fn advance(&mut self, samples: usize) -> Levels {
        let struck = self.entrance == Entrance::Struck;
        let mut levels = Levels {
            playing: [1.0; MAX_RUN],
            leaving: [0.0; MAX_RUN],
            fading: 0,
            shares_note: !struck,
        };
        let gains = levels.playing.iter_mut().zip(&mut levels.leaving);
        for (playing, leaving) in gains.take(samples) {
            if !self.is_fading() {
                break;
            }
            self.progress += self.step;
            let (old, new) = equal_power_gains(self.progress);
            self.struck_gain = (self.struck_gain + RISE_SPEED * self.step).min(1.0);
            *playing = if struck { self.struck_gain } else { new };
            *leaving = old;
            levels.fading += 1;
        }
        levels
    }

    /// The engine that plays, and the one that fades out during a change, each
    /// with its slot.
    pub(super) const fn both_mut(&mut self) -> [(usize, &mut E); 2] {
        let [first, second] = &mut self.engines;
        if self.playing == 0 {
            [(0, first), (1, second)]
        } else {
            [(1, second), (0, first)]
        }
    }
}

/// How loud the engines are for a run of samples during a change.
pub(super) struct Levels {
    pub playing: [f32; MAX_RUN],
    pub leaving: [f32; MAX_RUN],
    /// The samples, from the first on, in which the other engine still sounds.
    pub fading: usize,
    /// Whether that one plays the current note too, and is not left alone to fade
    /// out.
    pub shares_note: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crossfade_keeps_the_slot_and_ends_with_the_new_engine_alone() {
        let mut slots = Slots::new(1_000.0, 'a', '-');
        slots.change_to('b', Entrance::CrossFade);
        assert_eq!(
            slots.both_mut().map(|(slot, e)| (slot, *e)),
            [(1, 'b'), (0, 'a')]
        );
        let levels = slots.advance(15);
        assert!(levels.shares_note);
        assert_eq!(levels.fading, 15);
        for gain in [levels.playing[14], levels.leaving[14]] {
            assert!((gain - 0.707).abs() < 0.01);
        }
        // Another 15 samples are left of the change, give or take one.
        let levels = slots.advance(20);
        assert!((14..=16).contains(&levels.fading));
        assert_eq!(
            levels.playing[levels.fading..],
            [1.0; MAX_RUN][levels.fading..]
        );
        assert!(!slots.is_fading());
        assert_eq!(*slots.playing(), 'b');
        assert_eq!(slots.advance(1).fading, 0);
    }

    #[test]
    fn a_struck_engine_is_heard_at_once_and_the_other_left_alone() {
        let mut slots = Slots::new(1_000.0, 'a', '-');
        slots.change_to('b', Entrance::Struck);
        slots.for_each(|engine| assert_eq!(*engine, 'b'));
        let levels = slots.advance(1);
        assert!(!levels.shares_note);
        assert_eq!(levels.playing[0], 1.0);
        assert!(levels.leaving[0] < 1.0);
    }

    #[test]
    fn a_strike_during_a_crossfade_leaves_the_old_engine_alone_and_steps_nothing() {
        let mut slots = Slots::new(48_000.0, 'a', '-');
        slots.change_to('b', Entrance::CrossFade);
        let mut gains = [0.0, 1.0];
        let mut advance = |slots: &mut Slots<char>, samples: usize| {
            for _ in 0..samples {
                let levels = slots.advance(1);
                let now = [levels.playing[0], levels.leaving[0]];
                for (gain, now) in gains.iter_mut().zip(now) {
                    assert!((now - *gain).abs() < 0.01);
                    *gain = now;
                }
            }
            gains
        };
        advance(&mut slots, 300);
        slots.strike();
        assert_eq!(advance(&mut slots, 144)[0], 1.0);
        assert!(!slots.advance(1).shares_note);
    }

    #[test]
    fn a_long_run_is_as_many_short_ones() {
        let changing = || {
            let mut slots = Slots::new(1_000.0, 'a', '-');
            slots.change_to('b', Entrance::CrossFade);
            slots
        };
        let (mut long, mut short) = (changing(), changing());
        for _ in 0..2 {
            let levels = long.advance(MAX_RUN);
            for sample in 0..MAX_RUN {
                let one = short.advance(1);
                assert_eq!(one.playing[0], levels.playing[sample]);
                assert_eq!(one.leaving[0], levels.leaving[sample]);
                assert_eq!(one.fading == 1, sample < levels.fading);
            }
        }
    }
}
