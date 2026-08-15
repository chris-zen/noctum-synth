use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CHAIN_STIMULUS_REVISION: &str = "chain-loopback-stimulus-v1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioOutputRoute {
    pub device: String,
    pub channel: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StimulusProvenance {
    pub revision: String,
    pub kind: String,
    pub sample_rate_hz: u32,
    pub frame_count: usize,
    pub sync_frame: usize,
    pub sha256_f32le: String,
    pub sweep_start_frame: Option<usize>,
    pub sweep_frames: Option<usize>,
    pub sweep_start_hz: Option<f64>,
    pub sweep_end_hz: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct GeneratedStimulus {
    pub samples: Vec<f32>,
    pub provenance: StimulusProvenance,
}

pub fn chain_stimulus(
    case_id: &str,
    sample_rate_hz: u32,
    frame_count: usize,
) -> Option<GeneratedStimulus> {
    let sync_frame = (sample_rate_hz as usize / 4).min(frame_count.saturating_sub(1));
    if case_id.ends_with("/impulse") {
        let mut samples = vec![0.0; frame_count];
        if !samples.is_empty() {
            samples[sync_frame] = 0.5;
        }
        return Some(generated(
            samples,
            "impulse",
            sample_rate_hz,
            sync_frame,
            None,
        ));
    }
    if !case_id.contains("/log-sweep-") {
        return None;
    }

    let sweep_start_frame = sample_rate_hz as usize;
    let requested_sweep_frames = sample_rate_hz as usize * 10;
    let sweep_frames = requested_sweep_frames.min(frame_count.saturating_sub(sweep_start_frame));
    let start_hz = 20.0;
    let end_hz = 40_000.0_f64.min(f64::from(sample_rate_hz) * 0.45);
    let mut samples = vec![0.0; frame_count];
    if !samples.is_empty() {
        samples[sync_frame] = 0.5;
    }
    if sweep_frames > 1 {
        let duration = sweep_frames as f64 / f64::from(sample_rate_hz);
        let log_ratio = (end_hz / start_hz).ln();
        let fade_frames = (sample_rate_hz as usize / 50).min(sweep_frames / 2);
        for index in 0..sweep_frames {
            let time = index as f64 / f64::from(sample_rate_hz);
            let phase = std::f64::consts::TAU * start_hz * duration / log_ratio
                * ((log_ratio * time / duration).exp() - 1.0);
            let fade = if fade_frames == 0 {
                1.0
            } else if index < fade_frames {
                0.5 - 0.5 * (std::f64::consts::PI * index as f64 / fade_frames as f64).cos()
            } else if index >= sweep_frames - fade_frames {
                let remaining = (sweep_frames - 1 - index) as f64;
                0.5 - 0.5 * (std::f64::consts::PI * remaining / fade_frames as f64).cos()
            } else {
                1.0
            };
            samples[sweep_start_frame + index] = (0.25 * fade * phase.sin()) as f32;
        }
    }
    Some(generated(
        samples,
        "exponential_sine_sweep_with_sync_impulse",
        sample_rate_hz,
        sync_frame,
        Some((sweep_start_frame, sweep_frames, start_hz, end_hz)),
    ))
}

fn generated(
    samples: Vec<f32>,
    kind: &'static str,
    sample_rate_hz: u32,
    sync_frame: usize,
    sweep: Option<(usize, usize, f64, f64)>,
) -> GeneratedStimulus {
    let mut hasher = Sha256::new();
    for sample in &samples {
        hasher.update(sample.to_le_bytes());
    }
    let sha256_f32le = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    GeneratedStimulus {
        provenance: StimulusProvenance {
            revision: CHAIN_STIMULUS_REVISION.to_string(),
            kind: kind.to_string(),
            sample_rate_hz,
            frame_count: samples.len(),
            sync_frame,
            sha256_f32le,
            sweep_start_frame: sweep.map(|value| value.0),
            sweep_frames: sweep.map(|value| value.1),
            sweep_start_hz: sweep.map(|value| value.2),
            sweep_end_hz: sweep.map(|value| value.3),
        },
        samples,
    }
}

#[cfg(test)]
mod tests {
    use super::chain_stimulus;

    #[test]
    fn generation_is_deterministic_and_contains_sync_marker() {
        let first = chain_stimulus(
            "chain-loopback-v1/log-sweep-20hz-40khz-10s",
            96_000,
            1_152_000,
        )
        .unwrap();
        let second = chain_stimulus(
            "chain-loopback-v1/log-sweep-20hz-40khz-10s",
            96_000,
            1_152_000,
        )
        .unwrap();
        assert_eq!(first.samples, second.samples);
        assert_eq!(first.provenance, second.provenance);
        assert_eq!(first.samples[first.provenance.sync_frame], 0.5);
        assert_eq!(first.provenance.sweep_frames, Some(960_000));
    }
}
