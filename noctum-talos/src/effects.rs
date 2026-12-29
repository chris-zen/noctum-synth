//! The delay and the reverb that the voices send to, side by side.
//!
//! What comes back is added to the drums. Their memory is the host's, and neither
//! allocates nor clears it on the audio thread.

use noctum_core::dsp::effects::{
    DampedFeedbackDelay, DampedFeedbackDelaySettings, FdnReverb, ReverbSettings as TailSettings,
};
use noctum_placement::{audio_rate, control_rate};

use crate::{
    kit::{DelaySettings, ReverbSettings},
    laws::{
        LONGEST_DELAY_SECONDS, delay_feedback, delay_time_seconds, delay_tone_hz,
        reverb_decay_seconds, reverb_tone_hz,
    },
};

/// Most frames that [`Effects::process`] takes at once.
pub(crate) const MAX_RUN: usize = 32;
/// What [`FdnReverb<8>`] needs for its lines, with some room.
const REVERB_MEMORY_SECONDS: f32 = 0.4;
/// The delay line holds the drums at this level, which keeps its repeats clear of its
/// saturation.
const DELAY_LEVEL: f32 = 0.5;
const REVERB_GAIN: f32 = 2.0;
/// Quieter than this, about -100 dB, is silence.
const SILENCE: f32 = 1e-5;
/// How long an effect must stay that quiet, on top of its delay, to be over.
const SILENT_SECONDS: f32 = 0.25;

/// Samples of memory for the delay: its longest time and the two that interpolation
/// reads beyond it.
const fn delay_len(sample_rate: f32) -> usize {
    (LONGEST_DELAY_SECONDS * sample_rate) as usize + 4
}

/// Samples of memory that [`Effects::process`] is to be given.
pub(crate) const fn memory_len(sample_rate: f32) -> usize {
    delay_len(sample_rate) + (REVERB_MEMORY_SECONDS * sample_rate) as usize
}

pub(crate) struct Effects {
    sample_rate: f32,
    delay: DampedFeedbackDelay,
    reverb: FdnReverb<8>,
    echoes: DampedFeedbackDelaySettings,
    tail: TailSettings,
    delay_ring: Ring,
    reverb_ring: Ring,
    /// What the settings were made from: the powers in them take time.
    made_from: Option<(DelaySettings, ReverbSettings, f32)>,
}

impl Effects {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            delay: DampedFeedbackDelay::default(),
            reverb: FdnReverb::default(),
            echoes: DampedFeedbackDelaySettings::default(),
            tail: TailSettings::default(),
            delay_ring: Ring::default(),
            reverb_ring: Ring::default(),
            made_from: None,
        }
    }

    #[control_rate]
    pub fn set(&mut self, delay: &DelaySettings, reverb: &ReverbSettings, tempo_bpm: f32) {
        let from = Some((*delay, *reverb, tempo_bpm));
        if self.made_from == from {
            return;
        }
        self.made_from = from;
        let seconds = match delay.sync.beats() {
            None => delay_time_seconds(delay.time),
            Some(beats) => {
                let mut seconds = beats * 60.0 / tempo_bpm;
                // Halving keeps it straight, dotted or triplet, and on the beat.
                while seconds > LONGEST_DELAY_SECONDS {
                    seconds *= 0.5;
                }
                seconds
            }
        };
        self.echoes = DampedFeedbackDelaySettings {
            delay_samples: seconds * self.sample_rate,
            feedback: delay_feedback(delay.feedback),
            damping_hz: delay_tone_hz(delay.tone),
        };
        self.tail = TailSettings {
            decay_seconds: reverb_decay_seconds(reverb.decay),
            damping_hz: reverb_tone_hz(reverb.tone),
        };
    }

    /// Whether echoes or reverberation still sound.
    pub const fn is_ringing(&self) -> bool {
        self.delay_ring.is_on || self.reverb_ring.is_on
    }

    /// Adds to `left` and `right` what comes back for the sends. All are as long, and at
    /// most [`MAX_RUN`].
    #[audio_rate]
    pub fn process(
        &mut self,
        [to_delay, to_reverb]: [&mut [f32]; 2],
        [left, right]: [&mut [f32]; 2],
        memory: &mut [f32],
    ) {
        let frames = left.len();
        let (delay_memory, reverb_memory) =
            memory.split_at_mut(delay_len(self.sample_rate).min(memory.len()));
        let mut wet = [[0.0; MAX_RUN]; 2];
        let [first, second] = &mut wet;
        let (first, second) = (&mut first[..frames], &mut second[..frames]);

        if self.delay_ring.starts(to_delay) {
            to_delay
                .iter_mut()
                .for_each(|sample| *sample *= DELAY_LEVEL);
            self.delay
                .render(to_delay, first, delay_memory, self.echoes, self.sample_rate);
            for ((left, right), echo) in left.iter_mut().zip(&mut *right).zip(&*first) {
                *left += echo / DELAY_LEVEL;
                *right += echo / DELAY_LEVEL;
            }
            let after = self.echoes.delay_samples + SILENT_SECONDS * self.sample_rate;
            if self.delay_ring.ends([to_delay, first, first], after) {
                self.delay.clear();
            }
        }
        if self.reverb_ring.starts(to_reverb) {
            self.reverb.render(
                to_reverb,
                [&mut *first, &mut *second],
                reverb_memory,
                self.tail,
                self.sample_rate,
            );
            for (side, wet) in [(left, &*first), (right, &*second)] {
                for (side, wet) in side.iter_mut().zip(wet) {
                    *side += REVERB_GAIN * wet;
                }
            }
            let after = SILENT_SECONDS * self.sample_rate;
            if self.reverb_ring.ends([to_reverb, first, second], after) {
                self.reverb.clear();
            }
        }
    }

    /// Forgets all that would still come out.
    pub fn clear(&mut self) {
        self.delay.clear();
        self.reverb.clear();
        self.delay_ring = Ring::default();
        self.reverb_ring = Ring::default();
    }
}

/// Whether anything may still come out of an effect. One that is over costs nothing.
#[derive(Default)]
struct Ring {
    is_on: bool,
    quiet_frames: u32,
}

impl Ring {
    /// Whether the effect has anything to do, with `sent` going in.
    fn starts(&mut self, sent: &[f32]) -> bool {
        self.is_on |= sent.iter().any(|sample| sample.abs() >= SILENCE);
        self.is_on
    }

    /// Whether it has been quiet for `after` frames, with what went in and came out now.
    fn ends(&mut self, signals: [&[f32]; 3], after: f32) -> bool {
        let is_quiet = |signal: &[f32]| signal.iter().all(|sample| sample.abs() < SILENCE);
        if !signals.into_iter().all(is_quiet) {
            self.quiet_frames = 0;
            return false;
        }
        self.quiet_frames += signals[0].len() as u32;
        let ends = self.quiet_frames as f32 > after;
        if ends {
            *self = Self::default();
        }
        ends
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use noctum_core::tempo::DelaySync;

    use super::*;

    const RATE: f32 = 48_000.0;

    #[test]
    fn echoes_come_at_the_tempo_and_get_softer() {
        let [left, right] = click([1.0, 0.0], 2.0);
        assert_eq!(left, right);
        // Dotted eighths at 120 beats per minute.
        let at = |echo: usize| peak(&left[echo * 18_000 - 100..echo * 18_000 + 400]);
        assert!(at(1) > 0.1);
        assert!((0.1..0.6).contains(&(at(2) / at(1))), "{} {}", at(1), at(2));
        assert!(peak(&left[1_000..17_000]) < SILENCE);
    }

    #[test]
    fn the_reverb_falls_by_60_db_in_its_time_and_is_wide() {
        let [left, right] = click([0.0, 1.0], 4.0);
        let part = |from: f32| rms(&left[(from * RATE) as usize..][..4_800]);
        let seconds = reverb_decay_seconds(ReverbSettings::DEFAULT.decay);
        let fall = 20.0 * (part(0.2) / part(0.2 + 0.5 * seconds)).log10();
        assert!((20.0..45.0).contains(&fall), "{fall} dB");
        assert!(left != right);
    }

    #[test]
    fn they_end_and_the_next_sound_starts_clean() {
        let (mut effects, mut memory) = effects();
        let first = play(&mut effects, &mut memory, [1.0, 1.0], 14.0);
        assert!(!effects.is_ringing());
        assert!(peak(&first[0]) > 0.0);
        let silent = play(&mut effects, &mut memory, [0.0, 0.0], 0.5);
        assert_eq!(peak(&silent[0]), 0.0);
        play(&mut effects, &mut memory, [1.0, 1.0], 0.5);
        assert!(effects.is_ringing());
        effects.clear();
        let after = play(&mut effects, &mut memory, [0.0, 0.0], 1.0);
        assert_eq!(peak(&after[0]), 0.0);
    }

    #[test]
    fn the_most_feedback_stays_in_range() {
        let (mut effects, mut memory) = effects();
        let delay = DelaySettings {
            time: 0.0,
            sync: DelaySync::Off,
            feedback: 1.0,
            tone: 1.0,
        };
        let reverb = ReverbSettings {
            decay: 1.0,
            tone: 1.0,
        };
        effects.set(&delay, &reverb, 120.0);
        for _ in 0..100 {
            let [left, _] = play(&mut effects, &mut memory, [1.0, 1.0], 0.02);
            assert!(peak(&left) < 20.0);
        }
    }

    fn click(sends: [f32; 2], seconds: f32) -> [Vec<f32>; 2] {
        let (mut effects, mut memory) = effects();
        play(&mut effects, &mut memory, sends, seconds)
    }

    fn effects() -> (Effects, Vec<f32>) {
        let mut effects = Effects::new(RATE);
        effects.set(&DelaySettings::DEFAULT, &ReverbSettings::DEFAULT, 120.0);
        // Anything may be in the memory.
        (effects, vec![9.0; memory_len(RATE)])
    }

    /// What comes back for a pulse of 1 ms.
    fn play(
        effects: &mut Effects,
        memory: &mut [f32],
        sends: [f32; 2],
        seconds: f32,
    ) -> [Vec<f32>; 2] {
        let mut sides = [vec![], vec![]];
        for run in 0..(seconds * RATE) as usize / MAX_RUN {
            let level = if run == 0 { 1.0 } else { 0.0 };
            let [mut to_delay, mut to_reverb] = sends.map(|send| [level * send; MAX_RUN]);
            let mut wet = [[0.0; MAX_RUN]; 2];
            let [left, right] = &mut wet;
            effects.process([&mut to_delay, &mut to_reverb], [left, right], memory);
            sides[0].extend(wet[0]);
            sides[1].extend(wet[1]);
        }
        sides
    }

    fn peak(samples: &[f32]) -> f32 {
        samples
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    fn rms(samples: &[f32]) -> f32 {
        let power: f32 = samples.iter().map(|sample| sample * sample).sum();
        (power / samples.len() as f32).sqrt()
    }
}
