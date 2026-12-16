//! Pitch over time, including the fundamental of one part inside a mix.

use crate::stft::Grid;

/// Pitch grid of the tracker.
const STATES_PER_SEMITONE: f32 = 5.0;
/// Harmonics that vote for a fundamental, and how much less each next one counts.
const SALIENCE_HARMONICS: usize = 10;
const SALIENCE_DECAY: f32 = 0.84;
/// Score of calling a frame unpitched, relative to a strongly pitched frame.
const UNVOICED_SCORE: f32 = 0.25;
/// Cost per semitone of a small pitch move between frames.
const GLIDE_COST: f32 = 0.1;
/// Cost of jumping to another note, whatever the distance.
const JUMP_COST: f32 = 0.35;
/// Cost of starting or ending a pitched stretch.
const VOICING_COST: f32 = 0.1;
/// Moves up to this many states count as glides.
const GLIDE_STATES: usize = 3;

/// One frame of a frequency track.
pub struct FrequencyPoint {
    pub time_secs: f64,
    pub frequency_hz: f64,
}

/// Applies `estimator` to successive windows, keeping the frames it can read.
pub fn frequency_trajectory<E>(
    samples: &[f32],
    sample_rate_hz: f64,
    window_frames: usize,
    hop_frames: usize,
    expected_frequency: Option<f64>,
    estimator: impl Fn(&[f32], f64, Option<f64>) -> Result<f64, E>,
) -> Vec<FrequencyPoint> {
    let mut points = Vec::new();
    if window_frames == 0 || hop_frames == 0 || samples.len() < window_frames {
        return points;
    }
    let mut start = 0usize;
    while start + window_frames <= samples.len() {
        if let Ok(frequency) = estimator(
            &samples[start..start + window_frames],
            sample_rate_hz,
            expected_frequency,
        ) && frequency > 0.0
        {
            points.push(FrequencyPoint {
                time_secs: (start + window_frames / 2) as f64 / sample_rate_hz,
                frequency_hz: frequency,
            });
        }
        start += hop_frames;
    }
    points
}

/// The frequency within `reach` semitones of `expected` at which `window`
/// repeats best. The window should hold several periods.
pub fn pitch_near(window: &[f32], sample_rate: f32, expected: f32, reach: f32) -> Option<f32> {
    let ratio = (reach / 12.0).exp2();
    let period = sample_rate / expected;
    let shortest = ((period / ratio) as usize).max(2);
    let longest = (period * ratio).ceil() as usize + 1;
    if longest * 2 > window.len() {
        return None;
    }
    let length = window.len() - longest;
    let difference = |lag: usize| {
        let (mut difference, mut power) = (0.0f64, 0.0f64);
        for (a, b) in window[..length].iter().zip(&window[lag..lag + length]) {
            let (a, b) = (f64::from(*a), f64::from(*b));
            difference += (a - b) * (a - b);
            power += a * a + b * b;
        }
        difference / power.max(1e-20)
    };
    let values: Vec<f64> = (shortest - 1..=longest).map(difference).collect();
    let best = (1..values.len() - 1).min_by(|a, b| values[*a].total_cmp(&values[*b]))?;
    let (below, here, above) = (values[best - 1], values[best], values[best + 1]);
    // A minimum at the edge of the range, or a poor one, is not a period.
    if here > below || here > above || here > 0.3 {
        return None;
    }
    let curve = below - 2.0 * here + above;
    let offset = if curve > 0.0 {
        0.5 * (below - above) / curve
    } else {
        0.0
    };
    Some(sample_rate / ((shortest - 1 + best) as f64 + offset) as f32)
}

/// MIDI note number, with fraction, of a frequency.
pub fn hz_to_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// Frequency of a MIDI note number.
pub fn midi_to_hz(midi: f32) -> f32 {
    440.0 * ((midi - 69.0) / 12.0).exp2()
}

/// The fundamental in each frame of a spectrogram.
#[derive(Debug, Clone, PartialEq)]
pub struct PitchTrack {
    /// Seconds between frames.
    pub hop_s: f32,
    /// `None` where nothing pitched in range is heard.
    pub hz: Vec<Option<f32>>,
    /// Share of pitched frames where an octave above or below fits almost as well.
    pub octave_doubt: f32,
}

impl PitchTrack {
    /// Share of frames that are pitched.
    pub fn voiced_share(&self) -> f32 {
        self.hz.iter().flatten().count() as f32 / self.hz.len().max(1) as f32
    }

    /// Middle value of the pitched frames.
    pub fn median_hz(&self) -> Option<f32> {
        let mut voiced: Vec<f32> = self.hz.iter().flatten().copied().collect();
        voiced.sort_by(f32::total_cmp);
        voiced.get(voiced.len() / 2).copied()
    }
}

/// Follows the strongest harmonic series with a fundamental in `range_hz`
/// through `magnitudes`, whose bins are `bin_hz` apart.
///
/// Each frame scores candidate fundamentals by the peaks at their harmonics
/// minus what lies between them, and the best path through time is chosen, so a
/// single loud transient does not pull the track away.
pub fn track_pitch(magnitudes: &Grid, bin_hz: f32, hop_s: f32, range_hz: (f32, f32)) -> PitchTrack {
    let low = hz_to_midi(range_hz.0);
    let states = ((hz_to_midi(range_hz.1) - low) * STATES_PER_SEMITONE).max(1.0) as usize + 1;
    let candidates: Vec<f32> = (0..states)
        .map(|state| midi_to_hz(low + state as f32 / STATES_PER_SEMITONE))
        .collect();
    let compressed: Vec<f32> = magnitudes.values.iter().map(|value| value.sqrt()).collect();
    let scores: Vec<Vec<f32>> = compressed
        .chunks(magnitudes.bins)
        .map(|frame| {
            candidates
                .iter()
                .map(|hz| salience(frame, hz / bin_hz))
                .collect()
        })
        .collect();
    let path = best_path(&scores, reference_score(&scores));

    let mut doubtful = 0;
    let hz = path
        .iter()
        .enumerate()
        .map(|(frame, state)| {
            let state = (*state)?;
            let chosen = scores[frame][state];
            let octave = (12.0 * STATES_PER_SEMITONE) as usize;
            let rival = [state.checked_sub(octave), Some(state + octave)]
                .into_iter()
                .flatten()
                .filter_map(|state| scores[frame].get(state))
                .any(|score| *score > 0.85 * chosen);
            doubtful += usize::from(rival);
            Some(refine(magnitudes.frame(frame), bin_hz, candidates[state]))
        })
        .collect::<Vec<_>>();
    let voiced = hz.iter().flatten().count();
    PitchTrack {
        hop_s,
        hz,
        octave_doubt: doubtful as f32 / voiced.max(1) as f32,
    }
}

/// Moves `hz` to what the nearby peaks at its harmonics say, within 40 cents.
pub fn refine(magnitudes: &[f32], bin_hz: f32, hz: f32) -> f32 {
    let mut sum = 0.0;
    let mut weight = 0.0;
    for harmonic in 1..=SALIENCE_HARMONICS {
        let expected = hz * harmonic as f32 / bin_hz;
        let centre = expected.round() as usize;
        if centre + 3 >= magnitudes.len() {
            break;
        }
        let Some(peak) = (centre.saturating_sub(1).max(1)..=centre + 1)
            .max_by(|a, b| magnitudes[*a].total_cmp(&magnitudes[*b]))
        else {
            continue;
        };
        let (below, here, above) = (magnitudes[peak - 1], magnitudes[peak], magnitudes[peak + 1]);
        if here <= below || here < above {
            continue;
        }
        let [below, here_log, above] = [below, here, above].map(|value| value.max(1e-12).ln());
        let curve = below - 2.0 * here_log + above;
        let offset = if curve < 0.0 {
            0.5 * (below - above) / curve
        } else {
            0.0
        };
        sum += (peak as f32 + offset) * bin_hz / harmonic as f32 * here;
        weight += here;
    }
    let measured = sum / weight;
    if weight > 0.0 && (measured / hz).log2().abs() < 40.0 / 1200.0 {
        measured
    } else {
        hz
    }
}

/// Evidence for a fundamental at `bin` (fractional) in one compressed frame.
fn salience(frame: &[f32], bin: f32) -> f32 {
    let mut sum = 0.0;
    let mut weight = 1.0;
    for harmonic in 1..=SALIENCE_HARMONICS {
        let at = bin * harmonic as f32;
        if at as usize + 2 >= frame.len() {
            break;
        }
        // Read at the harmonic itself, with only as much slack as the grid of
        // candidates needs: a wider reach would score the midpoint between two
        // notes as well as either of them.
        let peak = [-0.25, 0.0, 0.25]
            .map(|offset| interpolate(frame, at + offset))
            .into_iter()
            .fold(0.0, f32::max);
        let between = frame[(bin * (harmonic as f32 - 0.5)).round() as usize];
        sum += weight * (peak - 0.5 * between);
        weight *= SALIENCE_DECAY;
    }
    sum.max(0.0)
}

/// Value of `frame` at a fractional bin.
fn interpolate(frame: &[f32], at: f32) -> f32 {
    let at = at.max(0.0);
    let below = at as usize;
    frame[below] + (frame[below + 1] - frame[below]) * (at - below as f32)
}

/// What a clearly pitched frame scores in this material.
fn reference_score(scores: &[Vec<f32>]) -> f32 {
    let mut best: Vec<f32> = scores
        .iter()
        .map(|frame| frame.iter().copied().fold(0.0, f32::max))
        .collect();
    best.sort_by(f32::total_cmp);
    best.get(best.len() * 9 / 10).copied().unwrap_or(0.0)
}

/// Viterbi over pitch states plus one unpitched state.
fn best_path(scores: &[Vec<f32>], reference: f32) -> Vec<Option<usize>> {
    let Some(states) = scores.first().map(Vec::len) else {
        return Vec::new();
    };
    if reference <= 0.0 {
        return vec![None; scores.len()];
    }
    let unvoiced = states;
    let mut total = vec![0.0f32; states + 1];
    let mut from: Vec<Vec<usize>> = Vec::with_capacity(scores.len());
    for frame in scores {
        let best_state = (0..states)
            .max_by(|a, b| total[*a].total_cmp(&total[*b]))
            .unwrap_or(0);
        let mut next = vec![0.0; states + 1];
        let mut previous = vec![unvoiced; states + 1];
        for state in 0..states {
            let mut best = (total[unvoiced] - VOICING_COST, unvoiced);
            let mut consider = |score: f32, origin: usize| {
                if score > best.0 {
                    best = (score, origin);
                }
            };
            consider(total[best_state] - JUMP_COST, best_state);
            let near = state.saturating_sub(GLIDE_STATES)..(state + GLIDE_STATES + 1).min(states);
            for origin in near {
                let semitones = state.abs_diff(origin) as f32 / STATES_PER_SEMITONE;
                consider(total[origin] - GLIDE_COST * semitones, origin);
            }
            next[state] = best.0 + frame[state] / reference;
            previous[state] = best.1;
        }
        let stay = total[unvoiced];
        let leave = total[best_state] - VOICING_COST;
        next[unvoiced] = stay.max(leave) + UNVOICED_SCORE;
        previous[unvoiced] = if stay >= leave { unvoiced } else { best_state };
        total = next;
        from.push(previous);
    }
    let mut state = (0..=states)
        .max_by(|a, b| total[*a].total_cmp(&total[*b]))
        .unwrap_or(unvoiced);
    let mut path = vec![None; scores.len()];
    for frame in (0..scores.len()).rev() {
        path[frame] = (state != unvoiced).then_some(state);
        state = from[frame][state];
    }
    path
}
