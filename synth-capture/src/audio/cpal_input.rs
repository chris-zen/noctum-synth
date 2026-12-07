use std::{
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use cpal::{
    SampleFormat, Stream, StreamConfig, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::audio::{
    AudioCounters, AudioError, AudioFormat, AudioHealth, AudioInput, stimulus::AudioOutputRoute,
};

const RING_SECONDS: usize = 8;
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
const STREAM_BUILD_TIMEOUT: Duration = Duration::from_secs(5);
const DEVICE_SETTLE_DELAY: Duration = Duration::from_millis(200);
const OPEN_ATTEMPTS: usize = 3;
const RATE_CHANGE_SETTLE: Duration = Duration::from_millis(1000);
const RESET_STABILIZE_ATTEMPTS: usize = 8;

#[derive(Clone, Debug)]
pub struct CpalInputConfig {
    pub device_name: String,
    pub sample_rate: u32,
    pub input_channel: u32,
    pub require_float32: bool,
}

pub struct CpalAudioInput {
    _stream: Stream,
    consumer: Consumer<f32>,
    counters: AudioCounters,
    stop: Arc<std::sync::atomic::AtomicBool>,
    format: AudioFormat,
}

impl CpalAudioInput {
    pub fn open(config: CpalInputConfig) -> Result<Self, AudioError> {
        Self::open_with_stop(config, Arc::new(std::sync::atomic::AtomicBool::new(false)))
    }

    /// Opens the input, retrying when the device changes sample rate under a
    /// freshly built stream (some USB interfaces fall back to another rate
    /// when idle, and CoreAudio invalidates the stream as it switches).
    pub fn open_with_stop(
        config: CpalInputConfig,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self, AudioError> {
        let mut last_error = None;
        for _ in 0..OPEN_ATTEMPTS {
            let mut input = Self::open_once(config.clone(), Arc::clone(&stop))?;
            thread::sleep(RATE_CHANGE_SETTLE);
            match input.health_error() {
                None => {
                    input.reset_health();
                    return Ok(input);
                }
                Some(err) => last_error = Some(err),
            }
        }
        Err(last_error.expect("at least one open attempt"))
    }

    fn open_once(
        config: CpalInputConfig,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = find_exact_input_device(&host, &config.device_name)?;
        let supported = choose_input_config(&device, &config)?;
        let stream_config: StreamConfig = supported.into();
        let channel_count = stream_config.channels as usize;
        let channel_index = config.input_channel as usize;
        if channel_index >= channel_count {
            return Err(AudioError::Config(format!(
                "input channel {} out of range for {} channel device `{}`",
                config.input_channel, channel_count, config.device_name
            )));
        }
        let capacity = (config.sample_rate as usize)
            .saturating_mul(RING_SECONDS)
            .max(8192);
        let (producer, consumer) = RingBuffer::<f32>::new(capacity);
        let counters = AudioCounters::default();
        let overflow = counters.overflow_handle();
        let errors = counters.error_handle();
        let stop_flag = Arc::clone(&stop);

        let stream = match supported.sample_format() {
            SampleFormat::F32 => build_input_stream::<f32, _>(
                &device,
                &stream_config,
                producer,
                channel_count,
                channel_index,
                overflow,
                errors,
                stop_flag,
                |sample| sample,
            )?,
            other => {
                return Err(AudioError::Config(format!(
                    "unsupported sample format {other:?}; Phase 4 requires F32"
                )));
            }
        };
        thread::sleep(DEVICE_SETTLE_DELAY);
        stream
            .play()
            .map_err(|err| AudioError::Stream(err.to_string()))?;
        thread::sleep(DEVICE_SETTLE_DELAY);
        let mut input = Self {
            _stream: stream,
            consumer,
            counters,
            stop,
            format: AudioFormat {
                sample_rate_hz: stream_config.sample_rate,
                channels: stream_config.channels,
                input_channel: config.input_channel,
                native_float32: matches!(supported.sample_format(), SampleFormat::F32),
            },
        };
        input.reset_health();
        Ok(input)
    }

    fn health_error(&self) -> Option<AudioError> {
        AudioError::from_health(&self.counters.snapshot())
    }

    fn drain_available(&mut self) {
        while self.consumer.pop().is_ok() {}
    }
}

impl AudioInput for CpalAudioInput {
    fn format(&self) -> AudioFormat {
        self.format
    }

    fn drain_frames(&mut self, frame_count: usize, dest: &mut Vec<f32>) -> Result<(), AudioError> {
        dest.clear();
        dest.reserve(frame_count);
        let deadline = Instant::now() + DRAIN_TIMEOUT;
        while dest.len() < frame_count {
            if self.stop.load(Ordering::SeqCst) {
                return Err(AudioError::Stream("stop requested".to_string()));
            }
            match self.consumer.pop() {
                Ok(sample) => dest.push(sample),
                Err(_) => {
                    if Instant::now() > deadline {
                        return Err(AudioError::Underrun {
                            expected: frame_count,
                            got: dest.len(),
                        });
                    }
                    if let Some(err) = self.health_error() {
                        return Err(err);
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }
        if let Some(err) = self.health_error() {
            return Err(err);
        }
        Ok(())
    }

    fn health(&self) -> AudioHealth {
        self.counters.snapshot()
    }

    fn reset_health(&mut self) {
        for _ in 0..RESET_STABILIZE_ATTEMPTS {
            self.drain_available();
            self.counters.reset();
            thread::sleep(Duration::from_millis(1));
            self.drain_available();
            if self.counters.snapshot().is_clean() {
                self.counters.reset();
                return;
            }
            self.counters.reset();
        }
        self.drain_available();
        self.counters.reset();
    }

    fn play_and_record(
        &mut self,
        route: &AudioOutputRoute,
        stimulus: &[f32],
        dest: &mut Vec<f32>,
    ) -> Result<(), AudioError> {
        let host = cpal::default_host();
        let device = find_exact_output_device(&host, &route.device)?;
        let supported = choose_output_config(&device, self.format.sample_rate_hz, route.channel)?;
        let config: StreamConfig = supported.into();
        let channels = config.channels as usize;
        let output_channel = route.channel as usize;
        let required_output_frames = stimulus
            .iter()
            .rposition(|sample| *sample != 0.0)
            .map_or(0, |index| index + 1);
        let samples = Arc::new(stimulus.to_vec());
        let cursor = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let callback_errors = self.counters.error_handle();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build_output_stream(
                &device,
                &config,
                Arc::clone(&samples),
                Arc::clone(&cursor),
                channels,
                output_channel,
                callback_errors,
            )?,
            other => {
                return Err(AudioError::Config(format!(
                    "output device `{}` does not provide float32 at {} Hz (found {other:?})",
                    route.device, self.format.sample_rate_hz
                )));
            }
        };
        stream
            .play()
            .map_err(|err| AudioError::Stream(err.to_string()))?;
        dest.clear();
        dest.reserve(stimulus.len());
        let mut chunk = Vec::with_capacity(4_800);
        while dest.len() < stimulus.len() {
            let wanted = 4_800.min(stimulus.len() - dest.len());
            self.drain_frames(wanted, &mut chunk)?;
            dest.extend_from_slice(&chunk);
        }
        drop(stream);
        if cursor.load(Ordering::Acquire) < required_output_frames {
            return Err(AudioError::Underrun {
                expected: required_output_frames,
                got: cursor.load(Ordering::Acquire),
            });
        }
        Ok(())
    }
}

impl Drop for CpalAudioInput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn choose_input_config(
    device: &cpal::Device,
    config: &CpalInputConfig,
) -> Result<SupportedStreamConfig, AudioError> {
    let ranges = device
        .supported_input_configs()
        .map_err(|err| AudioError::Config(err.to_string()))?;
    let matched = ranges
        .filter(|range| {
            range.channels() as u32 > config.input_channel
                && range.contains_rate(config.sample_rate)
                && (!config.require_float32 || matches!(range.sample_format(), SampleFormat::F32))
        })
        .map(|range| range.with_sample_rate(config.sample_rate))
        .find(|supported| {
            !config.require_float32 || matches!(supported.sample_format(), SampleFormat::F32)
        })
        .ok_or_else(|| {
            AudioError::Config(format!(
                "device `{}` has no matching input config for {} Hz channel {}",
                config.device_name, config.sample_rate, config.input_channel
            ))
        })?;
    if config.require_float32 && !matches!(matched.sample_format(), SampleFormat::F32) {
        return Err(AudioError::Config(
            "native float32 input required".to_string(),
        ));
    }
    Ok(matched)
}

fn find_exact_input_device(host: &cpal::Host, requested: &str) -> Result<cpal::Device, AudioError> {
    let devices = host
        .input_devices()
        .map_err(|err| AudioError::Config(err.to_string()))?;
    let mut available = Vec::new();
    let mut match_device = None;
    for device in devices {
        let Ok(description) = device.description() else {
            continue;
        };
        let name = description.name().to_string();
        if name == requested {
            if match_device.is_some() {
                return Err(AudioError::Config(format!(
                    "ambiguous audio input name `{requested}`"
                )));
            }
            match_device = Some(device);
        }
        available.push(name);
    }
    match_device.ok_or_else(|| AudioError::DeviceNotFound {
        requested: requested.to_string(),
        available: available.join(", "),
    })
}

fn find_exact_output_device(
    host: &cpal::Host,
    requested: &str,
) -> Result<cpal::Device, AudioError> {
    let devices = host
        .output_devices()
        .map_err(|err| AudioError::Config(err.to_string()))?;
    let mut available = Vec::new();
    let mut match_device = None;
    for device in devices {
        let Ok(description) = device.description() else {
            continue;
        };
        let name = description.name().to_string();
        if name == requested {
            if match_device.is_some() {
                return Err(AudioError::Config(format!(
                    "ambiguous audio output name `{requested}`"
                )));
            }
            match_device = Some(device);
        }
        available.push(name);
    }
    match_device.ok_or_else(|| AudioError::DeviceNotFound {
        requested: requested.to_string(),
        available: available.join(", "),
    })
}

fn choose_output_config(
    device: &cpal::Device,
    sample_rate: u32,
    output_channel: u32,
) -> Result<SupportedStreamConfig, AudioError> {
    device
        .supported_output_configs()
        .map_err(|err| AudioError::Config(err.to_string()))?
        .filter(|range| {
            range.channels() as u32 > output_channel
                && range.contains_rate(sample_rate)
                && matches!(range.sample_format(), SampleFormat::F32)
        })
        .map(|range| range.with_sample_rate(sample_rate))
        .next()
        .ok_or_else(|| {
            AudioError::Config(format!(
                "output device has no float32 config for {sample_rate} Hz channel {output_channel}"
            ))
        })
}

fn build_output_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    samples: Arc<Vec<f32>>,
    cursor: Arc<std::sync::atomic::AtomicUsize>,
    channel_count: usize,
    output_channel: usize,
    errors: Arc<std::sync::atomic::AtomicU64>,
) -> Result<Stream, AudioError> {
    device
        .build_output_stream(
            *config,
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channel_count) {
                    frame.fill(0.0);
                    let index = cursor.fetch_add(1, Ordering::AcqRel);
                    if let Some(sample) = samples.get(index) {
                        frame[output_channel] = *sample;
                    }
                }
            },
            move |_err| {
                errors.fetch_add(1, Ordering::AcqRel);
            },
            None,
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}

#[allow(clippy::too_many_arguments)]
fn build_input_stream<T, F>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut producer: Producer<f32>,
    channel_count: usize,
    channel_index: usize,
    overflow: Arc<std::sync::atomic::AtomicU64>,
    errors: Arc<std::sync::atomic::AtomicU64>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    convert: F,
) -> Result<Stream, AudioError>
where
    T: cpal::SizedSample,
    F: Fn(T) -> f32 + Send + 'static,
{
    let err_fn = move |err| {
        eprintln!("audio stream error: {err:?}");
        errors.fetch_add(1, Ordering::AcqRel);
    };
    device
        .build_input_stream(
            *config,
            move |data: &[T], _| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let mut dropped = 0u64;
                for frame in data.chunks(channel_count) {
                    if channel_index >= frame.len() {
                        continue;
                    }
                    let sample = convert(frame[channel_index]);
                    if producer.push(sample).is_err() {
                        dropped += 1;
                    }
                }
                if dropped > 0 {
                    overflow.fetch_add(dropped, Ordering::AcqRel);
                }
            },
            err_fn,
            Some(STREAM_BUILD_TIMEOUT),
        )
        .map_err(|err| AudioError::Stream(err.to_string()))
}
