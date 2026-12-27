//! Changing an engine while it sounds.

use synth_core::dsp::effects::equal_power_gains;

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

    pub(super) const fn playing_slot(&self) -> usize {
        self.playing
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

    /// Renders each engine that sounds and adds up the results.
    #[inline(always)]
    pub(super) fn render<T: core::ops::Add<Output = T>>(
        &mut self,
        mut render: impl FnMut(&mut E, SlotInput) -> T,
    ) -> T {
        let playing = SlotInput {
            slot: self.playing,
            gain: 1.0,
            plays_note: true,
        };
        if !self.is_fading() {
            return render(&mut self.engines[playing.slot], playing);
        }
        self.progress += self.step;
        let (old, new) = equal_power_gains(self.progress);
        let struck = self.entrance == Entrance::Struck;
        self.struck_gain = (self.struck_gain + RISE_SPEED * self.step).min(1.0);
        let playing = SlotInput {
            gain: if struck { self.struck_gain } else { new },
            ..playing
        };
        let leaving = SlotInput {
            slot: 1 - self.playing,
            gain: old,
            plays_note: !struck,
        };
        render(&mut self.engines[playing.slot], playing)
            + render(&mut self.engines[leaving.slot], leaving)
    }
}

/// What an engine needs to know of its slot to render a sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SlotInput {
    pub slot: usize,
    pub gain: f32,
    /// Not left alone to fade out.
    pub plays_note: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crossfade_keeps_the_slot_and_ends_with_the_new_engine_alone() {
        let mut slots = Slots::new(1_000.0, 'a', '-');
        slots.change_to('b', Entrance::CrossFade);
        let mut heard = [0.0; 2];
        for _ in 0..15 {
            slots.render(|engine, input| {
                assert_eq!(*engine, ['a', 'b'][input.slot]);
                assert!(input.plays_note);
                heard[input.slot] = input.gain;
                0.0
            });
        }
        assert!(heard.iter().all(|gain| (gain - 0.707).abs() < 0.01));
        for _ in 0..20 {
            slots.render(|_, _| 0.0);
        }
        assert!(!slots.is_fading());
        assert_eq!(*slots.playing(), 'b');
        assert_eq!(slots.render(|_, input| input.gain), 1.0);
    }

    #[test]
    fn a_struck_engine_is_heard_at_once_and_the_other_left_alone() {
        let mut slots = Slots::new(1_000.0, 'a', '-');
        slots.change_to('b', Entrance::Struck);
        slots.for_each(|engine| assert_eq!(*engine, 'b'));
        slots.render(|engine, input| {
            assert_eq!(input.plays_note, *engine == 'b');
            assert_eq!(input.gain == 1.0, *engine == 'b');
            0.0
        });
    }

    #[test]
    fn a_strike_during_a_crossfade_leaves_the_old_engine_alone_and_steps_nothing() {
        let mut slots = Slots::new(48_000.0, 'a', '-');
        slots.change_to('b', Entrance::CrossFade);
        let mut gains = [1.0, 0.0];
        let mut render = |slots: &mut Slots<char>, samples: usize| {
            for _ in 0..samples {
                slots.render(|_, input| {
                    assert!((input.gain - gains[input.slot]).abs() < 0.01);
                    gains[input.slot] = input.gain;
                    0.0
                });
            }
            gains
        };
        render(&mut slots, 300);
        slots.strike();
        assert_eq!(render(&mut slots, 144)[1], 1.0);
        slots.render(|engine, input| {
            assert_eq!(input.plays_note, *engine == 'b');
            0.0
        });
    }
}
