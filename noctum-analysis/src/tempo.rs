//! Tempo from the times notes start.

/// Tempos tried, in steps of half a beat per minute.
const LOWEST_BPM: f32 = 60.0;
const HIGHEST_BPM: f32 = 200.0;
/// Among tempos that fit about equally, the one nearest this is chosen.
const USUAL_BPM: f32 = 120.0;
/// Fits within this of the best count as equal.
const FIT_MARGIN: f32 = 0.02;
/// Fewer starts than this say nothing about tempo.
const MIN_ONSETS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo {
    pub bpm: f32,
    /// 0..1: how closely the notes sit on the eighth and sixteenth grids.
    pub fit: f32,
}

/// The tempo whose note grid the onset times fit best. Half and double
/// of the answer fit the same notes, so treat the octave as a guess.
pub fn estimate_tempo(onsets_s: &[f32]) -> Option<Tempo> {
    if onsets_s.len() < MIN_ONSETS {
        return None;
    }
    let first = onsets_s[0];
    // Distance of the onsets to a grid, as 1 (on it) down to 0.
    let on_grid = |step_s: f32| {
        let squared = onsets_s
            .iter()
            .map(|onset| {
                let steps = (onset - first) / step_s;
                (steps - steps.round()).powi(2)
            })
            .sum::<f32>()
            / onsets_s.len() as f32;
        (1.0 - 2.0 * squared.sqrt()).max(0.0)
    };
    let candidates: Vec<Tempo> = (0..)
        .map(|step| LOWEST_BPM + 0.5 * step as f32)
        .take_while(|bpm| *bpm <= HIGHEST_BPM)
        .map(|bpm| Tempo {
            bpm,
            // Counting the eighth-note grid too keeps a tempo half again as fast,
            // whose sixteenths also catch the notes, from winning.
            fit: 0.5 * (on_grid(15.0 / bpm) + on_grid(30.0 / bpm)),
        })
        .collect();
    let best = candidates.iter().map(|tempo| tempo.fit).fold(0.0, f32::max);
    candidates
        .into_iter()
        .filter(|tempo| tempo.fit >= best - FIT_MARGIN)
        .min_by(|a, b| {
            let distance = |tempo: &Tempo| (tempo.bpm / USUAL_BPM).log2().abs();
            distance(a).total_cmp(&distance(b))
        })
}

#[cfg(test)]
mod tests {
    use crate::tempo::estimate_tempo;

    #[test]
    fn eighth_notes_give_their_tempo() {
        for bpm in [96.0, 120.0, 134.0] {
            let onsets: Vec<f32> = [0, 1, 2, 3, 5, 6, 8, 11]
                .iter()
                .map(|step| 0.2 + *step as f32 * 30.0 / bpm)
                .collect();
            let tempo = estimate_tempo(&onsets).unwrap();
            assert!((tempo.bpm - bpm).abs() <= 1.0, "{bpm}: {tempo:?}");
            assert!(tempo.fit > 0.9);
        }
    }

    #[test]
    fn two_notes_have_no_tempo() {
        assert_eq!(estimate_tempo(&[0.0, 0.5]), None);
    }
}
