//! Pulling one part out of a mix.
//!
//! [`Separator`] is the seam for other methods; [`DspSeparator`] needs no model:
//! it uses where a part sits in the stereo image, how steady it is and, for a
//! single-voice part, the harmonics of its pitch.

pub mod harmonic;
pub mod hpss;
pub mod stereo;

use crate::{
    audio::Audio,
    error::Error,
    pitch::{PitchTrack, midi_to_hz, refine, track_pitch},
    separate::{
        harmonic::{HarmonicMask, harmonic_mask},
        hpss::{median_parts, share},
        stereo::similarity,
    },
    stft::{Grid, Stft},
};

/// Hop of every separation transform.
const HOP: usize = 512;
/// Window for most material, and for pitches too low for it to resolve.
const SHORT_WINDOW: usize = 4_096;
const LONG_WINDOW: usize = 8_192;
/// The mask spreads a pitch over this fraction of the window around its frames.
const SPREAD_PER_WINDOW: usize = 4;
/// A bass pitch below this needs the long window.
const LONG_WINDOW_BELOW_HZ: f32 = 45.0;
/// Median lengths of the steady/transient split.
const STEADY_S: f32 = 0.25;
const TRANSIENT_BINS: usize = 17;
/// How strongly a cell off the centre is suppressed.
const CENTRE_SHARPNESS: i32 = 4;
/// Default fundamental ranges.
const BASS_RANGE_HZ: (f32, f32) = (30.0, 350.0);
const LEAD_RANGE_HZ: (f32, f32) = (130.0, 2_000.0);
/// Verdict thresholds on the confidence.
const GOOD_CONFIDENCE: f32 = 0.6;
const USABLE_CONFIDENCE: f32 = 0.35;

/// The part to pull out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A single low line.
    Bass,
    /// A single melody line.
    Lead,
    /// Everything steady.
    Harmonic,
    /// Everything transient: drums and attacks.
    Percussive,
    /// What is the same in both channels.
    Centre,
    /// What differs between the channels.
    Side,
}

impl Target {
    pub const ALL: [Target; 6] = [
        Target::Bass,
        Target::Lead,
        Target::Harmonic,
        Target::Percussive,
        Target::Centre,
        Target::Side,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Target::Bass => "bass",
            Target::Lead => "lead",
            Target::Harmonic => "harmonic",
            Target::Percussive => "percussive",
            Target::Centre => "centre",
            Target::Side => "side",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.name() == name)
    }
}

/// A note the caller knows is being played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldNote {
    /// MIDI note number, fractions allowed.
    pub midi: f32,
    /// Seconds from the start of the audio.
    pub start_s: f32,
    pub length_s: f32,
}

/// What to extract and what is already known about it.
#[derive(Debug, Clone, PartialEq)]
pub struct SeparationRequest {
    pub target: Target,
    /// MIDI range of the fundamental, for [`Target::Bass`] and [`Target::Lead`].
    pub pitch_range: Option<(f32, f32)>,
    /// The notes of the part, if known; replaces pitch tracking.
    pub notes: Vec<HeldNote>,
}

impl SeparationRequest {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            pitch_range: None,
            notes: Vec::new(),
        }
    }
}

/// How far an extracted part can be relied on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Usable,
    Poor,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Good => "good",
            Verdict::Usable => "usable",
            Verdict::Poor => "poor",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quality {
    /// Extracted power over input power.
    pub energy_share: f32,
    /// Present for pitched targets.
    pub pitched: Option<PitchedQuality>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PitchedQuality {
    pub verdict: Verdict,
    /// 0..1: how far the loud harmonics stand above their surroundings.
    pub confidence: f32,
    /// Share of the audio in which the part was heard.
    pub voiced_share: f32,
    /// Above this frequency the harmonics are lost in the rest of the mix.
    pub usable_hz: f32,
    /// Share of pitched frames where the octave is uncertain.
    pub octave_doubt: f32,
}

/// The fundamental and window used, so that other audio can be passed through
/// the same harmonic sieve before comparing.
#[derive(Debug, Clone, PartialEq)]
pub struct HarmonicTemplate {
    pub window: usize,
    pub hop: usize,
    pub track: PitchTrack,
    /// 0..1 per harmonic, the fundamental first.
    pub confidence: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct Separation {
    pub extracted: Audio,
    /// The input minus the extracted part.
    pub residual: Audio,
    pub quality: Quality,
    pub template: Option<HarmonicTemplate>,
}

pub trait Separator {
    fn separate(&self, input: &Audio, request: &SeparationRequest) -> Result<Separation, Error>;
}

/// Signal-processing separation.
#[derive(Debug, Clone, Copy, Default)]
pub struct DspSeparator;

impl Separator for DspSeparator {
    fn separate(&self, input: &Audio, request: &SeparationRequest) -> Result<Separation, Error> {
        if input.frames() < LONG_WINDOW {
            return Err(Error::Invalid(
                "Too short to separate; give at least 0.2 s".to_owned(),
            ));
        }
        match request.target {
            Target::Bass | Target::Lead => pitched(input, request),
            Target::Harmonic | Target::Percussive => Ok(steadiness(input, request.target)),
            Target::Centre | Target::Side => position(input, request.target),
        }
    }
}

/// Channel transforms and, for stereo, how alike they are cell by cell.
struct Transforms {
    mid: Grid,
    channels: Vec<Stft>,
    similarity: Option<Grid>,
}

impl Transforms {
    fn new(input: &Audio, window: usize) -> Self {
        let channels: Vec<Stft> = input
            .channels
            .iter()
            .map(|channel| Stft::forward(channel, window, HOP))
            .collect();
        let mid = Stft::forward(&input.mono(), window, HOP).magnitudes();
        let similarity = match channels.as_slice() {
            [left, right] => Some(similarity(left, right)),
            _ => None,
        };
        Self {
            mid,
            channels,
            similarity,
        }
    }

    fn apply(&self, sample_rate: u32, mask: &Grid) -> Audio {
        Audio {
            sample_rate,
            channels: self
                .channels
                .iter()
                .map(|channel| channel.masked(mask).inverse())
                .collect(),
        }
    }
}

fn pitched(input: &Audio, request: &SeparationRequest) -> Result<Separation, Error> {
    let defaults = match request.target {
        Target::Lead => LEAD_RANGE_HZ,
        _ => BASS_RANGE_HZ,
    };
    let range = request
        .pitch_range
        .map_or(defaults, |(low, high)| (midi_to_hz(low), midi_to_hz(high)));
    if !(range.0 >= 20.0 && range.1 > range.0 && range.1 <= 5_000.0) {
        return Err(Error::Invalid(
            "The note range must rise and stay within 20 Hz to 5 kHz".to_owned(),
        ));
    }
    let lowest = request
        .notes
        .iter()
        .map(|note| midi_to_hz(note.midi))
        .fold(f32::INFINITY, f32::min);
    // Track with the long window first: it resolves every pitch in a bass range.
    let tracking_window = if request.target == Target::Bass {
        LONG_WINDOW
    } else {
        SHORT_WINDOW
    };
    let mut analysis = Prepared::new(input, tracking_window);
    let mut track = if request.notes.is_empty() {
        analysis.track(input.sample_rate, range)
    } else {
        analysis.track_notes(input.sample_rate, &request.notes)
    };
    // A shorter window follows notes better when the pitches allow it.
    let lowest = lowest.min(
        track
            .hz
            .iter()
            .flatten()
            .copied()
            .fold(f32::INFINITY, f32::min),
    );
    if tracking_window == LONG_WINDOW && lowest >= LONG_WINDOW_BELOW_HZ {
        analysis = Prepared::new(input, SHORT_WINDOW);
        track = resample_track(&track, analysis.transforms.mid.frames);
    }
    let bin_hz = input.sample_rate as f32 / analysis.window as f32;
    let HarmonicMask {
        mut mask,
        confidence,
        level,
    } = harmonic_mask(
        &analysis.centred,
        &analysis.steady,
        bin_hz,
        &track,
        analysis.window / (SPREAD_PER_WINDOW * HOP),
    );
    if let Some(similarity) = &analysis.transforms.similarity {
        mask.multiply(&sharpen(similarity));
    }
    let extracted = analysis.transforms.apply(input.sample_rate, &mask);

    let overall = weighted_mean(&confidence, &level);
    let voiced_share = track.voiced_share();
    let usable_hz = track.median_hz().map_or(0.0, |hz| {
        let last = confidence
            .iter()
            .rposition(|confidence| *confidence >= USABLE_CONFIDENCE);
        last.map_or(0.0, |index| (index + 1) as f32 * hz)
    });
    let verdict = if voiced_share < 0.05 || overall < USABLE_CONFIDENCE {
        Verdict::Poor
    } else if overall < GOOD_CONFIDENCE {
        Verdict::Usable
    } else {
        Verdict::Good
    };
    let quality = PitchedQuality {
        verdict,
        confidence: overall,
        voiced_share,
        usable_hz,
        octave_doubt: track.octave_doubt,
    };
    let template = HarmonicTemplate {
        window: analysis.window,
        hop: HOP,
        track,
        confidence,
    };
    Ok(finish(input, extracted, Some(quality), Some(template)))
}

/// The material a pitched part is looked for in: centre-weighted, with drums
/// turned down.
struct Prepared {
    window: usize,
    transforms: Transforms,
    centred: Grid,
    steady: Grid,
    harmonic: Grid,
}

impl Prepared {
    fn new(input: &Audio, window: usize) -> Self {
        let transforms = Transforms::new(input, window);
        let mut centred = transforms.mid.clone();
        if let Some(similarity) = &transforms.similarity {
            centred.multiply(&sharpen(similarity));
        }
        let (steady, transient) =
            median_parts(&centred, median_frames(input.sample_rate), TRANSIENT_BINS);
        let mut harmonic = centred.clone();
        harmonic.multiply(&share(&steady, &transient));
        Self {
            window,
            transforms,
            centred,
            steady,
            harmonic,
        }
    }

    fn track(&self, sample_rate: u32, range: (f32, f32)) -> PitchTrack {
        track_pitch(
            &self.harmonic,
            sample_rate as f32 / self.window as f32,
            HOP as f32 / sample_rate as f32,
            range,
        )
    }

    /// The track the known notes imply, tuned to what is heard.
    fn track_notes(&self, sample_rate: u32, notes: &[HeldNote]) -> PitchTrack {
        let bin_hz = sample_rate as f32 / self.window as f32;
        let hop_s = HOP as f32 / sample_rate as f32;
        let hz = (0..self.harmonic.frames)
            .map(|frame| {
                let time = frame as f32 * hop_s;
                notes
                    .iter()
                    .find(|note| time >= note.start_s && time < note.start_s + note.length_s)
                    .map(|note| refine(self.harmonic.frame(frame), bin_hz, midi_to_hz(note.midi)))
            })
            .collect();
        PitchTrack {
            hop_s,
            hz,
            octave_doubt: 0.0,
        }
    }
}

fn steadiness(input: &Audio, target: Target) -> Separation {
    let transforms = Transforms::new(input, SHORT_WINDOW);
    let (steady, transient) = median_parts(
        &transforms.mid,
        median_frames(input.sample_rate),
        TRANSIENT_BINS,
    );
    let mask = if target == Target::Harmonic {
        share(&steady, &transient)
    } else {
        share(&transient, &steady)
    };
    let extracted = transforms.apply(input.sample_rate, &mask);
    finish(input, extracted, None, None)
}

fn position(input: &Audio, target: Target) -> Result<Separation, Error> {
    let transforms = Transforms::new(input, SHORT_WINDOW);
    let Some(similarity) = &transforms.similarity else {
        return Err(Error::Invalid(
            "The audio is mono, so it has no centre or sides to tell apart".to_owned(),
        ));
    };
    let mask = if target == Target::Centre {
        sharpen(similarity)
    } else {
        Grid {
            values: similarity.values.iter().map(|value| 1.0 - value).collect(),
            ..similarity.clone()
        }
    };
    let extracted = transforms.apply(input.sample_rate, &mask);
    Ok(finish(input, extracted, None, None))
}

fn finish(
    input: &Audio,
    extracted: Audio,
    pitched: Option<PitchedQuality>,
    template: Option<HarmonicTemplate>,
) -> Separation {
    let residual = Audio {
        sample_rate: input.sample_rate,
        channels: input
            .channels
            .iter()
            .zip(&extracted.channels)
            .map(|(input, extracted)| {
                input
                    .iter()
                    .zip(extracted)
                    .map(|(input, extracted)| input - extracted)
                    .collect()
            })
            .collect(),
    };
    let power = |audio: &Audio| -> f64 {
        audio
            .channels
            .iter()
            .flatten()
            .map(|sample| f64::from(*sample).powi(2))
            .sum()
    };
    let energy_share = (power(&extracted) / power(input).max(1e-20)) as f32;
    Separation {
        extracted,
        residual,
        quality: Quality {
            energy_share,
            pitched,
        },
        template,
    }
}

fn sharpen(similarity: &Grid) -> Grid {
    Grid {
        values: similarity
            .values
            .iter()
            .map(|value| value.powi(CENTRE_SHARPNESS))
            .collect(),
        ..similarity.clone()
    }
}

/// Odd number of frames spanning [`STEADY_S`].
fn median_frames(sample_rate: u32) -> usize {
    ((STEADY_S * sample_rate as f32 / HOP as f32) as usize) | 1
}

/// The same track on a transform with another number of frames.
fn resample_track(track: &PitchTrack, frames: usize) -> PitchTrack {
    PitchTrack {
        hz: (0..frames)
            .map(|frame| track.hz.get(frame).copied().flatten())
            .collect(),
        ..track.clone()
    }
}

fn weighted_mean(values: &[f32], weights: &[f32]) -> f32 {
    let total: f32 = weights.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    values
        .iter()
        .zip(weights)
        .map(|(value, weight)| value * weight)
        .sum::<f32>()
        / total
}
