//! The notes of a single line: when each starts, how long it is held, and at
//! what pitch.
//!
//! This expects one note at a time, as in a recorded single note, a bass stem or
//! a solo melody. Chords come out as unpitched or as one of their notes.

use crate::{
    audio::Audio,
    onset::{level_curve, spectral_onsets},
    pitch::{hz_to_midi, track_pitch},
    preview::estimate_pitch,
    stft::Stft,
    tempo::{Tempo, estimate_tempo},
};

/// Level curve resolution.
const LEVEL_WINDOW_S: f32 = 0.02;
const LEVEL_HOP_S: f32 = 0.002;
/// Audio this far below the peak is silence, but at least this far.
const GATE_BELOW_PEAK_DB: f32 = 45.0;
const GATE_ABOVE_FLOOR_DB: f32 = 6.0;
const GATE_LEAST_BELOW_PEAK_DB: f32 = 20.0;
/// Silences shorter than this do not end a note, sounds shorter are not notes.
const MIN_SILENCE_S: f32 = 0.02;
const MIN_NOTE_S: f32 = 0.04;
/// A re-attack rises this much over the level just before it.
const REATTACK_DB: f32 = 4.0;
/// ...and follows a dip: an attack that is still swelling in is one note. Levels are
/// smoothed over `DIP_SMOOTH_S` first, so the ripple of a low pitch is not a dip.
const REATTACK_DIP_DB: f32 = 1.5;
const DIP_SMOOTH_S: f32 = 0.03;
const DIP_LOOKBACK_S: f32 = 0.25;
/// A new pitch must last this long to be a new note.
const MIN_PITCH_RUN_S: f32 = 0.07;
/// Window and hop of the pitch track used to find legato note changes.
const TRACK_WINDOW: usize = 4_096;
const TRACK_HOP: usize = 512;
const TRACK_RANGE_HZ: (f32, f32) = (30.0, 2_100.0);
/// Window of the per-note pitch measurement.
const PITCH_WINDOW: usize = 4_096;
const PITCH_WINDOWS: usize = 5;
/// The release must fall this much faster than what came before, and this fast.
const RELEASE_STEEPER_DB_S: f32 = 40.0;
const RELEASE_SLOPE_DB_S: f32 = -30.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    /// MIDI note number, with fraction.
    pub midi: f32,
    pub start_s: f32,
    /// How long the key was held, as far as can be told.
    pub length_s: f32,
    /// Peak level of the note.
    pub level_db: f32,
    /// 0..1: how clearly pitched the note is.
    pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transcription {
    pub notes: Vec<NoteEvent>,
    /// Offset of the whole line from A = 440 Hz tuning.
    pub tuning_cents: f32,
    pub tempo: Option<Tempo>,
    /// Sounds heard that had no clear pitch.
    pub unpitched: usize,
}

/// Transcribes the single line in `audio`.
pub fn transcribe(audio: &Audio) -> Transcription {
    let mono = audio.mono();
    let rate = audio.sample_rate;
    let levels = level_curve(&mono, rate, LEVEL_WINDOW_S, LEVEL_HOP_S);
    let Some(gate) = gate_level(&levels) else {
        return Transcription::default();
    };
    let track = PitchFrames::new(&mono, rate);
    let onsets = spectral_onsets(&mono, rate);
    let mut notes = Vec::new();
    let mut unpitched = 0;
    for (first, last) in sounding_regions(&levels, gate) {
        let mut starts = vec![first];
        starts.extend(splits(&levels, &onsets, &track, first, last));
        for (index, &start) in starts.iter().enumerate() {
            let next = starts.get(index + 1).copied();
            let start_s = if index == 0 {
                attack_start(&mono, rate, start)
            } else {
                start as f32 * LEVEL_HOP_S
            };
            let span = &levels[start..next.unwrap_or(last)];
            let level_db = span.iter().copied().fold(f32::MIN, f32::max);
            // A note that runs into the next one is held until then; one that dies
            // away was released somewhere before it became silent.
            let end_s = match next {
                Some(next) => next as f32 * LEVEL_HOP_S,
                None => start as f32 * LEVEL_HOP_S + note_off(span),
            };
            let sounding_end_s = next.unwrap_or(last) as f32 * LEVEL_HOP_S;
            match measure_pitch(&mono, rate, start_s, end_s.min(sounding_end_s)) {
                Some((midi, confidence)) => notes.push(NoteEvent {
                    midi,
                    start_s,
                    length_s: (end_s - start_s).max(MIN_NOTE_S),
                    level_db,
                    confidence,
                }),
                None => unpitched += 1,
            }
        }
    }
    let tempo = estimate_tempo(&notes.iter().map(|note| note.start_s).collect::<Vec<_>>());
    Transcription {
        tuning_cents: tuning_cents(&notes),
        notes,
        tempo,
        unpitched,
    }
}

/// Pitch frame by frame, for noticing note changes without a new attack.
struct PitchFrames {
    hop_s: f32,
    semitones: Vec<Option<f32>>,
}

impl PitchFrames {
    fn new(mono: &[f32], rate: u32) -> Self {
        let stft = Stft::forward(mono, TRACK_WINDOW, TRACK_HOP);
        let track = track_pitch(
            &stft.magnitudes(),
            rate as f32 / TRACK_WINDOW as f32,
            TRACK_HOP as f32 / rate as f32,
            TRACK_RANGE_HZ,
        );
        Self {
            hop_s: track.hop_s,
            semitones: track.hz.iter().map(|hz| hz.map(hz_to_midi)).collect(),
        }
    }

    /// Times at which the pitch settles on a different note.
    fn changes(&self, from_s: f32, to_s: f32) -> Vec<f32> {
        let first = (from_s / self.hop_s) as usize;
        let last = ((to_s / self.hop_s) as usize).min(self.semitones.len());
        let needed = ((MIN_PITCH_RUN_S / self.hop_s) as usize).max(2);
        let mut changes = Vec::new();
        let mut current: Option<f32> = None;
        let mut candidate: Option<(f32, usize, usize)> = None;
        for frame in first..last {
            let Some(pitch) = self.semitones[frame] else {
                candidate = None;
                continue;
            };
            // Further than a wide vibrato from the note in progress.
            if current.is_some_and(|current| (pitch - current).abs() < 0.7) {
                candidate = None;
                continue;
            }
            let (settling, since, count) = match candidate {
                Some((settling, since, count)) if (pitch - settling).abs() < 0.5 => {
                    (settling, since, count + 1)
                }
                _ => (pitch, frame, 1),
            };
            candidate = Some((settling, since, count));
            if count >= needed {
                if current.is_some() {
                    changes.push(since as f32 * self.hop_s);
                }
                current = Some(settling);
                candidate = None;
            }
        }
        changes
    }
}

/// The level below which the audio counts as silent, if it ever sounds.
fn gate_level(levels: &[f32]) -> Option<f32> {
    let peak = levels.iter().copied().fold(f32::MIN, f32::max);
    if peak < -70.0 {
        return None;
    }
    let mut sorted = levels.to_vec();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 10];
    Some(
        (peak - GATE_BELOW_PEAK_DB)
            .max((floor + GATE_ABOVE_FLOOR_DB).min(peak - GATE_LEAST_BELOW_PEAK_DB)),
    )
}

/// Runs of the level curve above the gate, as `[first, last)` indices.
fn sounding_regions(levels: &[f32], gate: f32) -> Vec<(usize, usize)> {
    let bridge = (MIN_SILENCE_S / LEVEL_HOP_S) as usize;
    let shortest = (MIN_NOTE_S / LEVEL_HOP_S) as usize;
    let mut regions: Vec<(usize, usize)> = Vec::new();
    for (index, level) in levels.iter().enumerate() {
        if *level <= gate {
            continue;
        }
        match regions.last_mut() {
            Some((_, last)) if index - *last <= bridge => *last = index + 1,
            _ => regions.push((index, index + 1)),
        }
    }
    regions.retain(|(first, last)| last - first >= shortest);
    regions
}

/// Level indices inside a sounding region where another note starts.
fn splits(
    levels: &[f32],
    onsets: &[f32],
    track: &PitchFrames,
    first: usize,
    last: usize,
) -> Vec<usize> {
    let index = |time_s: f32| (time_s / LEVEL_HOP_S).round() as usize;
    let margin = index(MIN_NOTE_S);
    let before = index(0.03);
    let after = index(0.025);
    let smooth = smoothed(levels, index(DIP_SMOOTH_S));
    let lookback = index(DIP_LOOKBACK_S);
    let reattacks = onsets.iter().map(|onset| index(*onset)).filter(|&at| {
        if at <= first + margin || at + margin >= last {
            return false;
        }
        // The deepest point just before the onset, and how far the level fell to get there.
        let from = at - before.min(at);
        let (trough, dip_low) = smooth[from..=at].iter().copied().enumerate().fold(
            (0, f32::MAX),
            |best, (offset, level)| {
                if level < best.1 {
                    (offset, level)
                } else {
                    best
                }
            },
        );
        let recent_high = smooth[first.max(at.saturating_sub(lookback))..=from + trough]
            .iter()
            .copied()
            .fold(f32::MIN, f32::max);
        if recent_high - dip_low < REATTACK_DIP_DB {
            return false;
        }
        let low = levels[at - before.min(at)..=at]
            .iter()
            .copied()
            .fold(f32::MAX, f32::min);
        let high = levels[at..(at + after).min(last)]
            .iter()
            .copied()
            .fold(f32::MIN, f32::max);
        high - low >= REATTACK_DB
    });
    let changes = track
        .changes(first as f32 * LEVEL_HOP_S, last as f32 * LEVEL_HOP_S)
        .into_iter()
        .map(|change| {
            // The spectral onset places the change more exactly than the track does.
            let near = onsets
                .iter()
                .copied()
                .filter(|onset| (onset - change).abs() < 0.08)
                .min_by(|a, b| (a - change).abs().total_cmp(&(b - change).abs()));
            index(near.unwrap_or(change))
        })
        .filter(|&at| at > first + margin && at + margin < last);
    let mut splits: Vec<usize> = reattacks.chain(changes).collect();
    splits.sort_unstable();
    splits.dedup_by(|next, kept| *next - *kept < margin);
    splits
}

/// `levels` averaged over `width` points around each.
fn smoothed(levels: &[f32], width: usize) -> Vec<f32> {
    let half = width / 2;
    (0..levels.len())
        .map(|at| {
            let span = &levels[at.saturating_sub(half)..(at + half + 1).min(levels.len())];
            span.iter().sum::<f32>() / span.len() as f32
        })
        .collect()
}

/// Where the sound of a region that starts at level index `first` begins.
fn attack_start(mono: &[f32], rate: u32, first: usize) -> f32 {
    let at = (first as f32 * LEVEL_HOP_S * rate as f32) as usize;
    let reach = (LEVEL_WINDOW_S * rate as f32) as usize;
    let from = at.saturating_sub(reach);
    let to = (at + 3 * reach).min(mono.len());
    let loudest = mono[from..to]
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let sample = mono[from..to]
        .iter()
        .position(|sample| sample.abs() > 0.05 * loudest)
        .map_or(at, |offset| from + offset);
    sample as f32 / rate as f32
}

/// Seconds into a dying note at which the key was let go: where a slow level
/// turns into a clearly faster fall. Without such a turn, the whole span.
fn note_off(levels: &[f32]) -> f32 {
    let whole = levels.len() as f32 * LEVEL_HOP_S;
    let peak = levels
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(index, _)| index);
    let tail = &levels[peak..];
    let shortest = (0.03 / LEVEL_HOP_S) as usize;
    if tail.len() < 3 * shortest {
        return whole;
    }
    let best = (shortest..tail.len() - shortest)
        .step_by(2)
        .map(|at| {
            let before = line_fit(&tail[..at]);
            let after = line_fit(&tail[at..]);
            (at, before, after)
        })
        .min_by(|a, b| (a.1.1 + a.2.1).total_cmp(&(b.1.1 + b.2.1)));
    match best {
        Some((at, (before, _), (after, _)))
            if after < RELEASE_SLOPE_DB_S && after < before - RELEASE_STEEPER_DB_S =>
        {
            (peak + at) as f32 * LEVEL_HOP_S
        }
        _ => whole,
    }
}

/// Slope in dB per second of the best line through `levels`, and the summed
/// squared error.
fn line_fit(levels: &[f32]) -> (f32, f32) {
    let count = levels.len() as f32;
    let mean_x = (count - 1.0) / 2.0;
    let mean_y = levels.iter().sum::<f32>() / count;
    let (mut xx, mut xy) = (0.0, 0.0);
    for (index, level) in levels.iter().enumerate() {
        let x = index as f32 - mean_x;
        xx += x * x;
        xy += x * (level - mean_y);
    }
    let slope = xy / xx.max(1e-9);
    let error = levels
        .iter()
        .enumerate()
        .map(|(index, level)| (level - mean_y - slope * (index as f32 - mean_x)).powi(2))
        .sum();
    (slope / LEVEL_HOP_S, error)
}

/// Median pitch over windows spread through the note.
fn measure_pitch(mono: &[f32], rate: u32, start_s: f32, end_s: f32) -> Option<(f32, f32)> {
    let first = ((start_s * rate as f32) as usize).min(mono.len());
    let last = ((end_s * rate as f32) as usize).clamp(first, mono.len());
    // Leave out the attack, where the pitch may still be settling.
    let first = first + (last - first) / 10;
    let window = PITCH_WINDOW.min(last - first);
    let room = last - first - window;
    let mut found: Vec<(f32, f32)> = (0..PITCH_WINDOWS)
        .filter_map(|index| {
            let at = first + room * index / (PITCH_WINDOWS - 1);
            estimate_pitch(&mono[at..at + window], rate as f32)
        })
        .map(|pitch| (hz_to_midi(pitch.hz), pitch.confidence))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.get(found.len() / 2).copied()
}

/// Pitch is only reported above 0.5; below this it is a guess worth a second look.
pub const DOUBT_CONFIDENCE: f32 = 0.7;
/// A note this far from the line's median pitch is probably a harmonic or a click.
const DOUBT_REGISTER_SEMITONES: f32 = 19.0;
/// Shorter than a played note of any ordinary tempo: a transient, not a note.
const DOUBT_SHORT_S: f32 = 0.06;

/// Why a transcribed note may not be a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doubt {
    /// Far from the rest of the line, as an overtone or a click is.
    OutOfRegister,
    /// The pitch was not clear.
    LowConfidence,
    /// Too short to be a played note.
    VeryShort,
}

impl Doubt {
    pub fn reason(self) -> &'static str {
        match self {
            Self::OutOfRegister => "far outside the register of the rest of the line",
            Self::LowConfidence => "pitch not clear",
            Self::VeryShort => "too short to be a played note",
        }
    }
}

/// For each note, why it is doubtful, if it is. Notes below `min_confidence`
/// count as unclear; pass [`DOUBT_CONFIDENCE`] for the usual limit.
pub fn doubts(notes: &[NoteEvent], min_confidence: f32) -> Vec<Option<Doubt>> {
    let mut pitches: Vec<f32> = notes.iter().map(|note| note.midi).collect();
    pitches.sort_by(f32::total_cmp);
    let median = pitches.get(pitches.len() / 2).copied().unwrap_or(0.0);
    notes
        .iter()
        .map(|note| {
            if (note.midi - median).abs() > DOUBT_REGISTER_SEMITONES {
                Some(Doubt::OutOfRegister)
            } else if note.confidence < min_confidence {
                Some(Doubt::LowConfidence)
            } else if note.length_s < DOUBT_SHORT_S {
                Some(Doubt::VeryShort)
            } else {
                None
            }
        })
        .collect()
}

/// How far the notes sit from equal temperament, averaged around the semitone.
pub fn tuning_cents(notes: &[NoteEvent]) -> f32 {
    let (mut sine, mut cosine) = (0.0, 0.0);
    for note in notes {
        let angle = std::f32::consts::TAU * (note.midi - note.midi.round());
        sine += angle.sin() * note.length_s;
        cosine += angle.cos() * note.length_s;
    }
    if notes.is_empty() {
        return 0.0;
    }
    sine.atan2(cosine) / std::f32::consts::TAU * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(midi: f32, length_s: f32, confidence: f32) -> NoteEvent {
        NoteEvent {
            midi,
            start_s: 0.0,
            length_s,
            level_db: -6.0,
            confidence,
        }
    }

    #[test]
    fn a_click_high_above_a_bass_line_is_doubtful_and_the_line_is_not() {
        let notes = [
            note(36.0, 0.4, 0.95),
            note(95.0, 0.05, 0.55),
            note(38.0, 0.4, 0.95),
            note(41.0, 0.4, 0.9),
        ];
        let found = doubts(&notes, DOUBT_CONFIDENCE);
        assert_eq!(found[1], Some(Doubt::OutOfRegister));
        assert_eq!([found[0], found[2], found[3]], [None; 3]);
    }

    #[test]
    fn unclear_and_very_short_notes_are_doubtful_for_their_own_reason() {
        let notes = [
            note(40.0, 0.4, 0.95),
            note(41.0, 0.4, 0.6),
            note(42.0, 0.03, 0.95),
        ];
        let found = doubts(&notes, DOUBT_CONFIDENCE);
        assert_eq!(
            found,
            [None, Some(Doubt::LowConfidence), Some(Doubt::VeryShort)]
        );
        assert_eq!(doubts(&notes, 0.0)[1], None);
    }
}
