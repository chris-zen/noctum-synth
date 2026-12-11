//! What each note of a single line sounds like, in numbers.
//!
//! A reference and a render of a patch are measured by the same code from the
//! same note list, so that their features can be compared one for one. Levels
//! are relative within a note, so overall loudness does not matter.

pub mod envelope;
pub mod harmonics;
pub mod timbre;

use crate::{
    audio::{Audio, db, rms},
    features::{
        envelope::{Envelope, envelope},
        harmonics::{HarmonicSlices, harmonic_slices},
        timbre::{Timbre, timbre},
    },
    pitch::{hz_to_midi, midi_to_hz, pitch_near},
    preview::{StereoSummary, estimate_pitch, stereo},
    stats::{Modulation, modulation},
    transcribe::NoteEvent,
};

/// Longest stretch after a note-off that still belongs to the note.
const MAX_TAIL_S: f32 = 2.0;
/// Pitch is read this often.
const PITCH_HOP_S: f32 = 0.01;
/// How far from the nominal note the pitch is looked for, in semitones.
const PITCH_REACH: f32 = 1.5;
/// Longest window of the open pitch search.
const HEARD_WINDOW: usize = 8_192;
/// Smallest vibrato worth reporting, in cents.
const LEAST_VIBRATO_CENTS: f32 = 5.0;
/// A note starting out of silence is aligned to its first audible sample.
const ALIGN_REACH_S: f32 = 0.05;
const SILENT_BEFORE_DB: f32 = 20.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Features {
    pub notes: Vec<NoteFeatures>,
    /// `None` for mono audio, which says nothing about width.
    pub stereo: Option<Stereo>,
    /// RMS level over the notes; features are otherwise independent of level.
    pub level_db: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stereo {
    pub correlation: f32,
    pub side_to_mid_db: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoteFeatures {
    pub note: NoteEvent,
    pub envelope: Envelope,
    pub pitch: PitchShape,
    pub harmonics: HarmonicSlices,
    pub timbre: Timbre,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PitchShape {
    /// Median distance from the nearest semitone of the note.
    pub cents: f32,
    /// Where the first 40 ms sit relative to that, for bends and glides.
    pub start_cents: f32,
    /// Depth in cents.
    pub vibrato: Option<Modulation>,
    /// Semitones from the nearest semitone of the note to the pitch actually
    /// heard, which can be an octave or more away from the note played.
    pub heard_semitones: Option<f32>,
}

/// Measures every note of `notes` in `audio`.
pub fn extract(audio: &Audio, notes: &[NoteEvent]) -> Features {
    let mono = audio.mono();
    let rate = audio.sample_rate;
    let mut measured = Vec::with_capacity(notes.len());
    let mut sounding: Vec<f32> = Vec::new();
    for (index, note) in notes.iter().enumerate() {
        let next = notes.get(index + 1).map(|next| next.start_s);
        let span = NoteSpan::new(&mono, rate, note, next);
        if span.samples.is_empty() {
            continue;
        }
        sounding.extend_from_slice(&span.samples[..span.held]);
        let pitch = pitch_shape(&span);
        let nominal = midi_to_hz(note.midi.round());
        let hz = nominal * (pitch.cents / 1200.0).exp2();
        measured.push(NoteFeatures {
            note: *note,
            envelope: envelope(&span, hz),
            harmonics: harmonic_slices(&span, hz),
            timbre: timbre(&span, hz),
            pitch,
        });
    }
    let stereo = audio.is_stereo().then(|| {
        let StereoSummary {
            correlation,
            side_to_mid_db,
            ..
        } = stereo(audio.left(), audio.right());
        Stereo {
            correlation,
            side_to_mid_db,
        }
    });
    Features {
        notes: measured,
        stereo,
        level_db: db(rms(&sounding)),
    }
}

/// The samples that belong to one note.
pub struct NoteSpan<'a> {
    pub rate: u32,
    /// From the note's start to the next note, the end of its tail or the end of
    /// the audio.
    pub samples: &'a [f32],
    /// Samples during which the key is held.
    pub held: usize,
    pub midi: f32,
    /// True when the next note cuts the tail off.
    pub cut_short: bool,
}

impl<'a> NoteSpan<'a> {
    fn new(mono: &'a [f32], rate: u32, note: &NoteEvent, next_s: Option<f32>) -> Self {
        let index =
            |time_s: f32| ((time_s.max(0.0) * rate as f32).round() as usize).min(mono.len());
        let start = aligned_start(mono, rate, note);
        let off = note.start_s + note.length_s;
        let tail_end = off + MAX_TAIL_S;
        let cut_short = next_s.is_some_and(|next| next < tail_end);
        let end = index(next_s.map_or(tail_end, |next| next.min(tail_end))).max(start);
        Self {
            rate,
            samples: &mono[start..end],
            held: index(off).clamp(start, end) - start,
            midi: note.midi,
            cut_short,
        }
    }
}

/// The first audible sample near the note's start, when it starts out of silence.
fn aligned_start(mono: &[f32], rate: u32, note: &NoteEvent) -> usize {
    let index = |time_s: f32| ((time_s.max(0.0) * rate as f32).round() as usize).min(mono.len());
    let nominal = index(note.start_s);
    let from = index(note.start_s - ALIGN_REACH_S);
    let to = index(note.start_s + ALIGN_REACH_S.max(note.length_s));
    let peak = mono[from..to]
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    if peak <= 0.0 {
        return nominal;
    }
    let before = &mono[from..index(note.start_s - ALIGN_REACH_S / 2.0)];
    let silent_before = before
        .iter()
        .all(|sample| db(sample.abs()) < db(peak) - SILENT_BEFORE_DB);
    if !silent_before {
        return nominal;
    }
    mono[from..to]
        .iter()
        .position(|sample| sample.abs() > 0.05 * peak)
        .map_or(nominal, |offset| from + offset)
}

fn pitch_shape(span: &NoteSpan<'_>) -> PitchShape {
    let rate = span.rate as f32;
    let nominal = midi_to_hz(span.midi.round());
    let window = ((3.0 * rate / nominal).max(0.02 * rate)) as usize;
    let hop = (PITCH_HOP_S * rate) as usize;
    let cents: Vec<f32> = (0..)
        .map(|frame| frame * hop)
        .take_while(|start| start + window <= span.held)
        .filter_map(|start| {
            pitch_near(
                &span.samples[start..start + window],
                rate,
                midi_to_hz(span.midi),
                PITCH_REACH,
            )
        })
        .map(|hz| 1200.0 * (hz / nominal).log2())
        .collect();
    let heard_semitones = heard_semitones(span);
    if cents.is_empty() {
        return PitchShape {
            cents: 100.0 * (span.midi - span.midi.round()),
            heard_semitones,
            ..PitchShape::default()
        };
    }
    let mut sorted = cents.clone();
    sorted.sort_by(f32::total_cmp);
    let middle = sorted[sorted.len() / 2];
    let early = &cents[..cents.len().min(4)];
    PitchShape {
        cents: middle,
        start_cents: early.iter().sum::<f32>() / early.len() as f32 - middle,
        // The first frames often bend into the note.
        vibrato: modulation(
            &cents[cents.len().min(4)..],
            PITCH_HOP_S,
            LEAST_VIBRATO_CENTS,
        ),
        heard_semitones,
    }
}

fn heard_semitones(span: &NoteSpan<'_>) -> Option<f32> {
    let held = &span.samples[..span.held.min(span.samples.len())];
    let window = HEARD_WINDOW.min(held.len() * 9 / 10);
    // Past the attack where there is room for it.
    let start = (held.len() / 10).min(held.len() - window);
    let pitch = estimate_pitch(&held[start..start + window], span.rate as f32)?;
    Some(hz_to_midi(pitch.hz) - span.midi.round())
}
