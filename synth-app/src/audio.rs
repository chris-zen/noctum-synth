//! Real-time audio via `cpal`.
//!
//! An output stream renders the synth engine and mixes in an optional input
//! stream (e.g. for monitoring an external source). Both streams are fully
//! configured and built before either is started, and they share the same
//! sample rate so the input can be summed directly into the output.
//!
//! The file is organised in two parts:
//!   1. **Stream setup** — all the `cpal` device/stream plumbing, in flow order.
//!   2. **Audio-thread processing** — the callback logic, free of `cpal` types.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SupportedStreamConfig, SupportedStreamConfigRange};
use parking_lot::RwLock;
use rtrb::RingBuffer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use synth_core::{
    VOICE_PACKS,
    dsp::{FilterOversampling, FilterType},
    midi::clock::MidiClockStatus,
    prophet_rev2::{ControlMessage, SynthEngineWithMemory},
};

/// How long to wait for `cpal` to switch the device sample rate and build a
/// stream. CoreAudio rate changes can take longer than the default, so give
/// them generous headroom before treating the build as failed.
const STREAM_BUILD_TIMEOUT: Duration = Duration::from_secs(5);
/// Pause after stopping streams or switching the output rate so CoreAudio can
/// settle before input devices (e.g. BlackHole) are opened or started.
const DEVICE_SETTLE_DELAY: Duration = Duration::from_millis(200);
const RECONNECT_INTERVAL: Duration = Duration::from_millis(500);
fn log_audio(message: impl AsRef<str>) {
    eprintln!("[audio] {}", message.as_ref());
}

fn wait_for_device_settle() {
    thread::sleep(DEVICE_SETTLE_DELAY);
}

fn describe_config(config: &AudioConfig) -> String {
    let rate = config
        .sample_rate
        .map(|rate| format!("{rate} Hz"))
        .unwrap_or_else(|| "device default".to_string());
    let output = format!(
        "{} ({})",
        config.output_device.as_deref().unwrap_or("system default"),
        describe_pair("outputs", config.output_pair)
    );
    let input = match config.input_device.as_deref() {
        Some(device) => format!("{device} ({})", describe_pair("inputs", config.input_pair)),
        None => "none".to_string(),
    };
    format!("output={output}, input={input}, rate={rate}")
}

use crate::engine::{
    self, AudioBlock, AudioCommand, AudioMetrics, SequencerPlaybackStatus, SynthEngineAudio,
    SynthEngineBridge, rebind_audio_channels,
};

// ============================================================================
// Audio manager
// ============================================================================

#[derive(Clone)]
pub struct AudioConfig {
    pub output_device: Option<String>,
    /// Stereo pair played on the output device; 0 is outputs 1+2.
    pub output_pair: u16,
    pub input_device: Option<String>,
    /// Stereo pair captured from the input device; 0 is inputs 1+2.
    pub input_pair: u16,
    pub sample_rate: Option<u32>,
    pub filter_oversampling: FilterOversampling,
    pub filter_type: FilterType,
}

#[derive(Clone, Default)]
pub struct AppliedAudioConfig {
    pub sample_rate: u32,
    pub sample_rate_setting: Option<u32>,
    pub applying: bool,
    pub error: Option<String>,
    pub generation: u64,
}

#[derive(Clone)]
pub struct AudioManager {
    request_tx: mpsc::Sender<AudioConfig>,
    applied: Arc<RwLock<AppliedAudioConfig>>,
}

impl AudioManager {
    pub fn start(
        bridge: SynthEngineBridge,
        engine_audio: SynthEngineAudio,
        initial: AudioConfig,
    ) -> Self {
        let (request_tx, request_rx) = mpsc::channel();
        let applied = Arc::new(RwLock::new(AppliedAudioConfig::default()));
        let applied_thread = applied.clone();
        std::thread::spawn(move || {
            run_audio_thread(bridge, engine_audio, initial, request_rx, applied_thread);
        });
        Self {
            request_tx,
            applied,
        }
    }

    pub fn apply(&self, config: AudioConfig) {
        {
            let mut applied = self.applied.write();
            applied.applying = true;
            applied.error = None;
        }
        let _ = self.request_tx.send(config);
    }

    pub fn applied(&self) -> AppliedAudioConfig {
        self.applied.read().clone()
    }
}

#[allow(dead_code)]
struct AudioSession(Option<cpal::Stream>, cpal::Stream);

fn run_audio_thread(
    bridge: SynthEngineBridge,
    mut engine_audio: SynthEngineAudio,
    initial: AudioConfig,
    request_rx: mpsc::Receiver<AudioConfig>,
    applied: Arc<RwLock<AppliedAudioConfig>>,
) {
    let host = cpal::default_host();
    let mut session: Option<AudioSession> = None;
    let mut generation: u64 = 0;
    let mut last_good_config = initial.clone();
    let disconnected = Arc::new(AtomicBool::new(false));
    let session_generation = Arc::new(AtomicU64::new(0));

    let options = |mode, fallback_allowed| SessionOptions {
        mode,
        fallback_allowed,
        disconnected: disconnected.clone(),
        session_generation: session_generation.clone(),
    };

    log_audio("Starting audio engine");
    log_available_outputs(&host);

    session_generation.fetch_add(1, Ordering::SeqCst);
    let init_options = options(SessionMode::Initial, true);
    match start_session(&host, engine_audio, &initial, &init_options) {
        Ok((new_session, info)) => {
            generation += 1;
            let mut applied_state = applied_audio_config(&info, None);
            applied_state.generation = generation;
            *applied.write() = applied_state;
            session = Some(new_session);
            last_good_config = effective_config(&initial, &info);
        }
        Err(err) => {
            log_audio(format!("Failed to start audio: {err}"));
            *applied.write() = AppliedAudioConfig {
                applying: false,
                error: Some(err),
                generation,
                ..AppliedAudioConfig::default()
            };
        }
    }

    loop {
        match request_rx.recv_timeout(RECONNECT_INTERVAL) {
            Ok(config) => {
                log_audio(format!(
                    "Restarting audio ({})...",
                    describe_config(&config)
                ));
                drop(session.take());
                log_audio("Stopped previous audio session");
                wait_for_device_settle();
                engine_audio = rebind_audio_channels(&bridge);
                disconnected.store(false, Ordering::SeqCst);
                session_generation.fetch_add(1, Ordering::SeqCst);

                match probe_session(&host, &config, true) {
                    Ok(probed) => {
                        let build_opts = options(SessionMode::Restart, true);
                        match build_session(&host, engine_audio, &config, &probed, &build_opts) {
                            Ok(new_session) => {
                                let info = session_info(&config, &probed);
                                generation += 1;
                                let mut applied_state = applied_audio_config(&info, None);
                                applied_state.generation = generation;
                                *applied.write() = applied_state;
                                session = Some(new_session);
                                last_good_config = effective_config(&config, &info);
                            }
                            Err(err) => {
                                log_audio(format!("Failed to apply audio config: {err}"));
                                engine_audio = rebind_audio_channels(&bridge);
                                session_generation.fetch_add(1, Ordering::SeqCst);
                                let rec = options(SessionMode::Recovery, true);
                                match start_session(&host, engine_audio, &last_good_config, &rec) {
                                    Ok((recovered, info)) => {
                                        generation += 1;
                                        let mut applied_state = applied_audio_config(
                                            &info,
                                            Some(format!("{err} (reverted to previous settings)")),
                                        );
                                        applied_state.generation = generation;
                                        *applied.write() = applied_state;
                                        session = Some(recovered);
                                    }
                                    Err(recover_err) => {
                                        *applied.write() = AppliedAudioConfig {
                                            applying: false,
                                            error: Some(format!(
                                                "{err}; recovery failed: {recover_err}"
                                            )),
                                            generation,
                                            ..applied.read().clone()
                                        };
                                    }
                                }
                            }
                        }
                    }
                    Err(err) => {
                        log_audio(format!("Audio config probe failed: {err}"));
                        session_generation.fetch_add(1, Ordering::SeqCst);
                        let rec = options(SessionMode::Recovery, true);
                        match start_session(&host, engine_audio, &last_good_config, &rec) {
                            Ok((recovered, info)) => {
                                generation += 1;
                                let mut applied_state = applied_audio_config(
                                    &info,
                                    Some(format!("{err} (kept previous settings)")),
                                );
                                applied_state.generation = generation;
                                *applied.write() = applied_state;
                                session = Some(recovered);
                            }
                            Err(recover_err) => {
                                *applied.write() = AppliedAudioConfig {
                                    applying: false,
                                    error: Some(format!("{err}; recovery failed: {recover_err}")),
                                    generation,
                                    ..applied.read().clone()
                                };
                            }
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !disconnected.load(Ordering::SeqCst) {
                    continue;
                }
                log_audio(
                    "Audio device disconnected — will reconnect automatically when available",
                );
                drop(session.take());
                wait_for_device_settle();

                loop {
                    match request_rx.recv_timeout(RECONNECT_INTERVAL) {
                        Ok(config) => {
                            log_audio(format!(
                                "Reconfiguring while disconnected ({})...",
                                describe_config(&config)
                            ));
                            engine_audio = rebind_audio_channels(&bridge);
                            disconnected.store(false, Ordering::SeqCst);
                            session_generation.fetch_add(1, Ordering::SeqCst);

                            match probe_session(&host, &config, true) {
                                Ok(probed) => {
                                    let build_opts = options(SessionMode::Restart, true);
                                    match build_session(
                                        &host,
                                        engine_audio,
                                        &config,
                                        &probed,
                                        &build_opts,
                                    ) {
                                        Ok(new_session) => {
                                            let info = session_info(&config, &probed);
                                            generation += 1;
                                            let mut applied_state =
                                                applied_audio_config(&info, None);
                                            applied_state.generation = generation;
                                            *applied.write() = applied_state;
                                            session = Some(new_session);
                                            last_good_config = effective_config(&config, &info);
                                            break;
                                        }
                                        Err(err) => {
                                            log_audio(format!(
                                                "Reconfig failed while reconnecting: {err}"
                                            ));
                                            engine_audio = rebind_audio_channels(&bridge);
                                            session_generation.fetch_add(1, Ordering::SeqCst);
                                            let rec = options(SessionMode::Recovery, true);
                                            match start_session(
                                                &host,
                                                engine_audio,
                                                &last_good_config,
                                                &rec,
                                            ) {
                                                Ok((recovered, info)) => {
                                                    generation += 1;
                                                    let mut applied_state = applied_audio_config(
                                                        &info,
                                                        Some(format!(
                                                            "{err} (reverted to previous settings)"
                                                        )),
                                                    );
                                                    applied_state.generation = generation;
                                                    *applied.write() = applied_state;
                                                    session = Some(recovered);
                                                    break;
                                                }
                                                Err(recover_err) => {
                                                    *applied.write() = AppliedAudioConfig {
                                                        applying: false,
                                                        error: Some(format!(
                                                            "{err}; recovery failed: {recover_err}"
                                                        )),
                                                        generation,
                                                        ..applied.read().clone()
                                                    };
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                                Err(err) => {
                                    log_audio(format!("Audio config probe failed: {err}"));
                                    session_generation.fetch_add(1, Ordering::SeqCst);
                                    let rec = options(SessionMode::Recovery, true);
                                    match start_session(
                                        &host,
                                        engine_audio,
                                        &last_good_config,
                                        &rec,
                                    ) {
                                        Ok((recovered, info)) => {
                                            generation += 1;
                                            let mut applied_state = applied_audio_config(
                                                &info,
                                                Some(format!("{err} (kept previous settings)")),
                                            );
                                            applied_state.generation = generation;
                                            *applied.write() = applied_state;
                                            session = Some(recovered);
                                            break;
                                        }
                                        Err(recover_err) => {
                                            *applied.write() = AppliedAudioConfig {
                                                applying: false,
                                                error: Some(format!(
                                                    "{err}; recovery failed: {recover_err}"
                                                )),
                                                generation,
                                                ..applied.read().clone()
                                            };
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            engine_audio = rebind_audio_channels(&bridge);
                            session_generation.fetch_add(1, Ordering::SeqCst);
                            let rec = options(SessionMode::Recovery, false);
                            match start_session(&host, engine_audio, &last_good_config, &rec) {
                                Ok((new_session, info)) => {
                                    generation += 1;
                                    let mut applied_state = applied_audio_config(&info, None);
                                    applied_state.generation = generation;
                                    *applied.write() = applied_state;
                                    session = Some(new_session);
                                    disconnected.store(false, Ordering::SeqCst);
                                    log_audio("Reconnected to audio device");
                                    break;
                                }
                                Err(_) => {
                                    // Device not yet available — retry next interval
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

struct SessionInfo {
    sample_rate: u32,
    sample_rate_setting: Option<u32>,
}

fn session_info(_config: &AudioConfig, probed: &ProbedSession) -> SessionInfo {
    SessionInfo {
        sample_rate: probed.sample_rate,
        sample_rate_setting: probed.output.sample_rate_setting,
    }
}

fn applied_audio_config(info: &SessionInfo, error: Option<String>) -> AppliedAudioConfig {
    AppliedAudioConfig {
        sample_rate: info.sample_rate,
        sample_rate_setting: info.sample_rate_setting,
        applying: false,
        error,
        generation: 0,
    }
}

fn effective_config(config: &AudioConfig, info: &SessionInfo) -> AudioConfig {
    AudioConfig {
        output_device: config.output_device.clone(),
        output_pair: config.output_pair,
        input_device: config.input_device.clone(),
        input_pair: config.input_pair,
        sample_rate: info.sample_rate_setting,
        filter_oversampling: config.filter_oversampling,
        filter_type: config.filter_type,
    }
}

struct ProbedOutput {
    output: Output,
}

struct ProbedSession {
    output: Output,
    sample_rate: u32,
}

#[derive(Clone, Copy)]
enum SessionMode {
    Initial,
    Restart,
    Recovery,
}

#[derive(Clone)]
struct SessionOptions {
    mode: SessionMode,
    fallback_allowed: bool,
    disconnected: Arc<AtomicBool>,
    session_generation: Arc<AtomicU64>,
}

fn probe_session(
    host: &cpal::Host,
    config: &AudioConfig,
    fallback_allowed: bool,
) -> Result<ProbedSession, String> {
    let ProbedOutput { output } = probe_output(
        host,
        config.output_device.as_deref(),
        config.sample_rate,
        config.output_pair,
        fallback_allowed,
    )?;
    let sample_rate = output.sample_rate as u32;

    if let Some(filter) = config.input_device.as_deref() {
        let devices: Vec<cpal::Device> = host
            .input_devices()
            .map(|devices| devices.collect())
            .unwrap_or_default();
        let Some(device) = find_device(&devices, filter) else {
            return Err(format!("No audio input matching \"{filter}\"."));
        };
        choose_input_config(&device, sample_rate, config.input_pair)?;
    }

    Ok(ProbedSession {
        output,
        sample_rate,
    })
}

fn probe_output(
    host: &cpal::Host,
    filter: Option<&str>,
    desired_rate: Option<u32>,
    pair: u16,
    fallback_allowed: bool,
) -> Result<ProbedOutput, String> {
    open_output(host, filter, desired_rate, pair, false, fallback_allowed)
        .map(|output| ProbedOutput { output })
}

fn start_session(
    host: &cpal::Host,
    engine_audio: SynthEngineAudio,
    config: &AudioConfig,
    options: &SessionOptions,
) -> Result<(AudioSession, SessionInfo), String> {
    let probed = probe_session(host, config, options.fallback_allowed)?;
    let session = build_session(host, engine_audio, config, &probed, options)?;
    Ok((session, session_info(config, &probed)))
}

fn build_session(
    host: &cpal::Host,
    engine_audio: SynthEngineAudio,
    config: &AudioConfig,
    probed: &ProbedSession,
    options: &SessionOptions,
) -> Result<AudioSession, String> {
    let output = &probed.output;
    let output_name = device_name(&output.device);

    log_audio(format!(
        "Configuring output \"{output_name}\" at {} Hz, {}ch, playing {}",
        probed.sample_rate,
        output.channels,
        describe_pair("outputs", output.pair)
    ));
    if !stream_builds(&output.device, &output.config) {
        return Err(format!(
            "Output \"{output_name}\" refused {} Hz",
            probed.sample_rate
        ));
    }
    wait_for_device_settle();

    let (input_stream, input_consumer) = if let Some(filter) = config.input_device.as_deref() {
        log_audio(format!(
            "Opening input \"{filter}\" at {} Hz",
            probed.sample_rate
        ));
        let input = open_input(
            host,
            filter,
            probed.sample_rate,
            config.input_pair,
            mix_channel_count(output.channels),
            options.disconnected.clone(),
            options.session_generation.clone(),
        )
        .ok_or_else(|| format!("Failed to open audio input \"{filter}\"."))?;
        (Some(input.stream), Some(input.consumer))
    } else {
        (None, None)
    };

    let renderer = Renderer::new(
        engine_audio,
        output.sample_rate,
        output.channels,
        output.pair_channels,
        input_consumer,
        config.filter_oversampling,
        config.filter_type,
    )?;
    let output_stream = build_output_stream(
        &output.device,
        output.config,
        renderer,
        options.disconnected.clone(),
        options.session_generation.clone(),
    )
    .ok_or_else(|| "Failed to build audio output stream.".to_string())?;

    log_audio("Starting output stream");
    output_stream
        .play()
        .map_err(|err| format!("Failed to start audio output stream: {err}"))?;

    if input_stream.is_some() {
        log_audio("Waiting for output clock to settle before starting input");
        wait_for_device_settle();
        if let Some(ref stream) = input_stream {
            log_audio("Starting input stream");
            stream
                .play()
                .map_err(|err| format!("Failed to start audio input stream: {err}"))?;
        }
    }

    match options.mode {
        SessionMode::Initial => {
            log_audio(format!("Audio session ready at {} Hz", probed.sample_rate))
        }
        SessionMode::Restart => log_audio(format!(
            "Audio restart complete at {} Hz",
            probed.sample_rate
        )),
        SessionMode::Recovery => log_audio(format!("Audio recovered at {} Hz", probed.sample_rate)),
    }

    Ok(AudioSession(input_stream, output_stream))
}

// ============================================================================
// Stream setup
// ============================================================================

// --- output ---------------------------------------------------------------

/// A resolved output device and its negotiated stream configuration.
struct Output {
    device: cpal::Device,
    config: SupportedStreamConfig,
    sample_rate: f32,
    channels: usize,
    pair: u16,
    /// Device channels `(left, right)` the stereo mix is played on.
    pair_channels: (usize, usize),
    sample_rate_setting: Option<u32>,
}

fn sample_rate_setting_for_ui(requested: Option<u32>, actual_hz: u32) -> Option<u32> {
    match requested {
        None => None,
        Some(requested_hz) if requested_hz == actual_hz => Some(requested_hz),
        Some(_) => Some(actual_hz),
    }
}

/// Resolves the output device (by name filter, else default) and its config.
/// `pair` belongs to the filtered device, so a fallback device plays outputs 1+2.
fn open_output(
    host: &cpal::Host,
    filter: Option<&str>,
    desired_rate: Option<u32>,
    pair: u16,
    verify_build: bool,
    fallback_allowed: bool,
) -> Result<Output, String> {
    let unavailable = || "No audio output device available.".to_string();
    let devices: Vec<cpal::Device> = host
        .output_devices()
        .map(|devices| devices.collect())
        .unwrap_or_default();

    let (device, pair) = match (
        filter,
        filter.and_then(|filter| find_device(&devices, filter)),
    ) {
        (_, Some(device)) => (device, pair),
        (Some(filter), None) if !fallback_allowed => {
            log_audio(format!(
                "Audio output \"{filter}\" not available — waiting for device"
            ));
            return Err(unavailable());
        }
        (filter, None) => {
            if let Some(filter) = filter {
                log_audio(format!(
                    "No audio output matching \"{filter}\"; falling back to system default"
                ));
            }
            (host.default_output_device().ok_or_else(unavailable)?, 0)
        }
    };

    let Some(config) = choose_output_config(&device, desired_rate, pair, verify_build) else {
        return Err(match max_output_channels(&device) {
            Some(channels) if pair > 0 => format!(
                "Output \"{}\" has {channels} channel(s); {} unavailable.",
                device_name(&device),
                describe_pair("outputs", pair)
            ),
            _ => unavailable(),
        });
    };
    let sample_rate = config.sample_rate() as f32;
    let actual_hz = sample_rate as u32;
    let channels = config.channels() as usize;
    let pair_channels = channel_pair(pair, channels).ok_or_else(unavailable)?;
    let sample_rate_setting = sample_rate_setting_for_ui(desired_rate, actual_hz);

    Ok(Output {
        device,
        config,
        sample_rate,
        channels,
        pair,
        pair_channels,
        sample_rate_setting,
    })
}

fn log_available_outputs(host: &cpal::Host) {
    let devices: Vec<cpal::Device> = host
        .output_devices()
        .map(|devices| devices.collect())
        .unwrap_or_default();
    log_audio("Available audio outputs:");
    for (index, device) in devices.iter().enumerate() {
        log_audio(format!("  [{index}] {}", device_name(device)));
    }
}

/// Picks a stereo F32 output config, or the smallest one reaching stereo pair
/// `pair`, preferring `desired_rate` when supported and otherwise falling back to
/// the device default.
fn choose_output_config(
    device: &cpal::Device,
    desired_rate: Option<u32>,
    pair: u16,
    verify_build: bool,
) -> Option<SupportedStreamConfig> {
    let default = device.default_output_config().ok()?;
    let has_pair = |channels: u16| channel_pair(pair, usize::from(channels)).is_some();

    if let Some(rate) = desired_rate {
        let at_rate = device.supported_output_configs().ok().and_then(|configs| {
            configs
                .filter(|config| {
                    config.sample_format() == SampleFormat::F32
                        && config.contains_rate(rate)
                        && has_pair(config.channels())
                })
                .min_by_key(|config| {
                    // Prefer stereo, then the smallest channel count that supports the rate.
                    if config.channels() == 2 {
                        0
                    } else {
                        config.channels()
                    }
                })
                .map(|config| config.with_sample_rate(rate))
        });
        // A device may *advertise* a rate (via `supported_output_configs`) yet
        // still refuse to actually switch to it — e.g. when it is clock-locked
        // by an active aggregate device or an external clock source. CoreAudio
        // reports this only when the stream is built, so verify buildability
        // here and fall back to the device default when the switch is rejected.
        if let Some(config) = at_rate {
            if !verify_build || stream_builds(device, &config) {
                return Some(config);
            }
            log_audio(format!(
                "Device advertises {rate} Hz but refused to switch to it \
                 (likely clock-locked); using device default"
            ));
        } else {
            log_audio(format!(
                "Requested sample rate {rate} Hz unsupported; using device default"
            ));
        }
    }

    let default_rate = default.sample_rate();
    let stereo_f32 = device.supported_output_configs().ok().and_then(|configs| {
        configs
            .filter(|config| {
                config.sample_format() == SampleFormat::F32 && has_pair(config.channels())
            })
            .min_by_key(|config| {
                if config.channels() == 2 {
                    0
                } else {
                    config.channels()
                }
            })
            .map(|config| {
                if config.contains_rate(default_rate) {
                    config.with_sample_rate(default_rate)
                } else {
                    let clamped =
                        default_rate.clamp(config.min_sample_rate(), config.max_sample_rate());
                    config.with_sample_rate(clamped)
                }
            })
    });

    stereo_f32.or_else(|| has_pair(default.channels()).then_some(default))
}

/// Attempts to build (and immediately drop) a no-op output stream to confirm
/// the device will actually accept `config`. This surfaces CoreAudio rate/format
/// rejections that only appear at build time rather than during enumeration.
fn stream_builds(device: &cpal::Device, config: &SupportedStreamConfig) -> bool {
    device
        .build_output_stream(
            (*config).into(),
            |_data: &mut [f32], _info: &cpal::OutputCallbackInfo| {},
            |_err| {},
            Some(STREAM_BUILD_TIMEOUT),
        )
        .is_ok()
}

/// Builds the output stream, wiring the audio callback to the [`Renderer`].
fn build_output_stream(
    device: &cpal::Device,
    config: SupportedStreamConfig,
    mut renderer: Renderer,
    disconnected: Arc<AtomicBool>,
    session_generation: Arc<AtomicU64>,
) -> Option<cpal::Stream> {
    let my_gen = session_generation.load(Ordering::SeqCst);
    device
        .build_output_stream(
            config.into(),
            move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| renderer.render(data),
            move |err| {
                log_audio(format!("output stream error: {err}"));
                if session_generation.load(Ordering::SeqCst) == my_gen {
                    disconnected.store(true, Ordering::SeqCst);
                }
            },
            Some(STREAM_BUILD_TIMEOUT),
        )
        .map_err(|err| eprintln!("build_output_stream error: {err}"))
        .ok()
}

// --- input ----------------------------------------------------------------

/// A built (but not yet started) input stream and the ring it feeds.
struct Input {
    stream: cpal::Stream,
    consumer: rtrb::Consumer<f32>,
}

/// Resolves the named input device, requiring it to run at exactly `sample_rate`
/// (to match the output), and builds its capture stream. Returns `None` (with a
/// logged reason) when the input is unavailable, disabling input.
fn open_input(
    host: &cpal::Host,
    filter: &str,
    sample_rate: u32,
    pair: u16,
    out_channels: usize,
    disconnected: Arc<AtomicBool>,
    session_generation: Arc<AtomicU64>,
) -> Option<Input> {
    let devices: Vec<cpal::Device> = host
        .input_devices()
        .map(|devices| devices.collect())
        .unwrap_or_default();

    let Some(device) = find_device(&devices, filter) else {
        log_audio(format!(
            "No audio input matching \"{filter}\"; input disabled"
        ));
        return None;
    };

    let config = match choose_input_config(&device, sample_rate, pair) {
        Ok(config) => config,
        Err(err) => {
            log_audio(format!("{err} Input disabled."));
            log_supported_input_configs(&device);
            return None;
        }
    };

    let in_channels = usize::from(config.channels());
    let (left, right) = channel_pair(pair, in_channels)?;
    let capacity = engine::MAX_AUDIO_BUF * out_channels * 4;
    let (producer, consumer) = RingBuffer::<f32>::new(capacity);
    let capture = InputCapture {
        producer,
        in_channels,
        left,
        right,
        out_channels,
    };
    let stream = build_input_stream(&device, config, capture, disconnected, session_generation)?;

    log_audio(format!(
        "Input \"{}\" configured at {sample_rate} Hz, {in_channels}ch, capturing {}",
        device_name(&device),
        describe_pair("inputs", pair)
    ));
    Some(Input { stream, consumer })
}

/// Selects an F32 input config running at exactly `sample_rate` that has the
/// channels of stereo pair `pair`, or says why there is none.
fn choose_input_config(
    device: &cpal::Device,
    sample_rate: u32,
    pair: u16,
) -> Result<SupportedStreamConfig, String> {
    let configs: Vec<SupportedStreamConfig> = device
        .supported_input_configs()
        .map(|configs| {
            configs
                .filter(|config| {
                    config.sample_format() == SampleFormat::F32 && config.contains_rate(sample_rate)
                })
                .map(|config| config.with_sample_rate(sample_rate))
                .collect()
        })
        .unwrap_or_default();

    let Some(max_channels) = configs.iter().map(|config| config.channels()).max() else {
        return Err(format!(
            "Input \"{}\" cannot run at {sample_rate}Hz (must match output rate).",
            device_name(device)
        ));
    };

    configs
        .into_iter()
        .find(|config| channel_pair(pair, usize::from(config.channels())).is_some())
        .ok_or_else(|| {
            format!(
                "Input \"{}\" has {max_channels} channel(s) at {sample_rate}Hz; {} unavailable.",
                device_name(device),
                describe_pair("inputs", pair)
            )
        })
}

/// Builds the input stream, wiring the capture callback to [`InputCapture`].
fn build_input_stream(
    device: &cpal::Device,
    config: SupportedStreamConfig,
    mut capture: InputCapture,
    disconnected: Arc<AtomicBool>,
    session_generation: Arc<AtomicU64>,
) -> Option<cpal::Stream> {
    let my_gen = session_generation.load(Ordering::SeqCst);
    device
        .build_input_stream(
            config.into(),
            move |data: &[f32], _info: &cpal::InputCallbackInfo| capture.capture(data),
            move |err| {
                log_audio(format!("input stream error: {err}"));
                if session_generation.load(Ordering::SeqCst) == my_gen {
                    disconnected.store(true, Ordering::SeqCst);
                }
            },
            Some(STREAM_BUILD_TIMEOUT),
        )
        .map_err(|err| eprintln!("build_input_stream error: {err}"))
        .ok()
}

/// Logs a device's supported input configs, to explain why it was rejected.
fn log_supported_input_configs(device: &cpal::Device) {
    let Ok(configs) = device.supported_input_configs() else {
        return;
    };
    eprintln!("  supported input configs:");
    for config in configs {
        eprintln!(
            "    {}ch {:?} {}-{} Hz",
            config.channels(),
            config.sample_format(),
            config.min_sample_rate(),
            config.max_sample_rate(),
        );
    }
}

// --- device helpers (also used by the settings UI) ------------------------

pub fn list_output_devices() -> Vec<String> {
    device_names(cpal::default_host().output_devices().ok())
}

pub fn list_input_devices() -> Vec<String> {
    device_names(cpal::default_host().input_devices().ok())
}

/// Most output channels offered by the device matching `filter`, or `None` when
/// it is not available.
pub fn output_channel_count(filter: &str) -> Option<u16> {
    let devices: Vec<cpal::Device> = cpal::default_host().output_devices().ok()?.collect();
    max_output_channels(&find_device(&devices, filter)?)
}

/// Most input channels offered by the device matching `filter`, or `None` when
/// it is not available.
pub fn input_channel_count(filter: &str) -> Option<u16> {
    let devices: Vec<cpal::Device> = cpal::default_host().input_devices().ok()?.collect();
    let device = find_device(&devices, filter)?;
    max_f32_channels(device.supported_input_configs().ok()?)
}

fn max_output_channels(device: &cpal::Device) -> Option<u16> {
    max_f32_channels(device.supported_output_configs().ok()?)
}

fn max_f32_channels(configs: impl Iterator<Item = SupportedStreamConfigRange>) -> Option<u16> {
    configs
        .filter(|config| config.sample_format() == SampleFormat::F32)
        .map(|config| config.channels())
        .max()
}

fn device_names<I: Iterator<Item = cpal::Device>>(devices: Option<I>) -> Vec<String> {
    let Some(devices) = devices else {
        return Vec::new();
    };
    devices
        .filter_map(|device| {
            device
                .description()
                .ok()
                .map(|desc| desc.name().to_string())
        })
        .collect()
}

fn device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|desc| desc.name().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

fn find_device(devices: &[cpal::Device], filter: &str) -> Option<cpal::Device> {
    let filter_lower = filter.to_lowercase();
    devices
        .iter()
        .find(|device| {
            device
                .description()
                .map(|desc| desc.name().to_lowercase().contains(&filter_lower))
                .unwrap_or(false)
        })
        .cloned()
}

// --- channel pairs --------------------------------------------------------

/// Number of selectable stereo pairs on a device with `channels` channels. A
/// mono device counts as one; an unpaired last channel is not selectable.
pub fn channel_pair_count(channels: u16) -> u16 {
    if channels == 1 { 1 } else { channels / 2 }
}

/// Channel numbers of stereo pair `pair` on a device with `channels` channels.
pub fn channel_pair_label(pair: u16, channels: u16) -> String {
    if channels == 1 && pair == 0 {
        "1".to_string()
    } else {
        let first = u32::from(pair) * 2 + 1;
        format!("{first}+{}", first + 1)
    }
}

/// Stereo pair `pair` as named in logs and errors.
fn describe_pair(direction: &str, pair: u16) -> String {
    format!("{direction} {}", channel_pair_label(pair, 2))
}

/// Device channel indices `(left, right)` of stereo pair `pair`, or `None` when
/// the device has too few channels. A mono device serves as both sides.
fn channel_pair(pair: u16, channels: usize) -> Option<(usize, usize)> {
    if channels == 1 {
        return (pair == 0).then_some((0, 0));
    }
    let left = usize::from(pair) * 2;
    (left + 1 < channels).then_some((left, left + 1))
}

// ============================================================================
// Audio-thread processing (no `cpal` types below this line)
// ============================================================================

/// Renders the synth on the audio thread, mixes in captured input, and reports
/// spectrum blocks and timing metrics back to the UI.
struct Renderer {
    engine_audio: SynthEngineAudio,
    engine: SynthEngineWithMemory<Box<[f32]>, VOICE_PACKS, 2>,
    timing: AudioTiming,
    input: Option<rtrb::Consumer<f32>>,
    input_enabled: Arc<AtomicBool>,
    analysis_enabled: Arc<AtomicBool>,
    sample_rate: f32,
    channels: usize,
    output_pair: (usize, usize),
    last_midi_clock_status: MidiClockStatus,
    last_layer_playback_status: synth_core::prophet_rev2::LayerPlaybackStatus,
    last_sequencer_playback: [SequencerPlaybackStatus; 2],
    analysis_frame_position: u64,
}

impl Renderer {
    fn new(
        engine_audio: SynthEngineAudio,
        sample_rate: f32,
        channels: usize,
        output_pair: (usize, usize),
        input: Option<rtrb::Consumer<f32>>,
        filter_oversampling: FilterOversampling,
        filter_type: FilterType,
    ) -> Result<Self, String> {
        let input_enabled = engine_audio.input_enabled.clone();
        let analysis_enabled = engine_audio.analysis_enabled.clone();
        // Stereo delays need one second of history per channel to match the
        // Rev2's documented maximum. Heap storage avoids a large audio-thread
        // stack object at high host sample rates.
        let effects_memory = vec![0.0; sample_rate.max(1.0) as usize * 4].into_boxed_slice();
        let mut engine = SynthEngineWithMemory::<_, VOICE_PACKS, 2>::new_with_effects_memory(
            sample_rate,
            effects_memory,
        )
        .map_err(|error| format!("Invalid synth effects-memory layout: {error:?}"))?;
        engine.set_filter_oversampling(filter_oversampling);
        engine.set_filter_type(filter_type);
        log_audio(format!(
            "Filter oversampling: {:?} ({}x)",
            filter_oversampling,
            filter_oversampling.factor(sample_rate)
        ));
        let last_midi_clock_status = engine.midi_clock_status();
        let last_layer_playback_status = engine.playback_status();
        Ok(Self {
            engine_audio,
            engine,
            timing: AudioTiming::default(),
            input,
            input_enabled,
            analysis_enabled,
            sample_rate,
            channels,
            output_pair,
            last_midi_clock_status,
            last_layer_playback_status,
            last_sequencer_playback: [SequencerPlaybackStatus::default(); 2],
            analysis_frame_position: 0,
        })
    }

    /// Fills one interleaved output buffer: drains control messages, renders the
    /// synth, mixes in any input, plays the result on the selected output pair,
    /// and publishes spectrum/timing feedback.
    fn render(&mut self, data: &mut [f32]) {
        let callback_start = Instant::now();
        let frames = data.len() / self.channels;
        let deadline = Duration::from_secs_f64(frames as f64 / self.sample_rate as f64);

        // Oversampling can be changed from the settings UI in bursts. Apply
        // only the last requested mode per callback so the audio thread does
        // not repeatedly clear decimator state while rendering.
        let mut pending_oversampling = None;
        let mut pending_filter_type = None;

        self.engine_audio.control.drain(|command| match command {
            AudioCommand::Program(patch) => self.engine.apply_patch_owned(patch),
            AudioCommand::Control(ControlMessage::SetFilterOversampling(oversampling)) => {
                pending_oversampling = Some(oversampling);
            }
            AudioCommand::Control(ControlMessage::SetFilterType(filter_type)) => {
                pending_filter_type = Some(filter_type);
            }
            AudioCommand::Control(message) => self.engine.handle_control(message),
        });

        if let Some(oversampling) = pending_oversampling {
            self.engine.set_filter_oversampling(oversampling);
        }
        if let Some(filter_type) = pending_filter_type {
            self.engine.set_filter_type(filter_type);
        }

        let render_start = Instant::now();
        // The mix is rendered at the front of the buffer, then spread onto the
        // device's channels.
        let mix_channels = mix_channel_count(self.channels);
        let mix = &mut data[..frames * mix_channels];
        self.engine.process_interleaved(mix, mix_channels);
        let analysis_enabled = self.analysis_enabled.load(Ordering::Relaxed);
        if analysis_enabled {
            capture_analysis_chunks(
                mix,
                self.input.as_mut(),
                mix_channels,
                frames,
                self.input_enabled.load(Ordering::Relaxed),
                self.analysis_frame_position,
                &mut self.engine_audio.feedback,
            );
        } else if let Some(consumer) = self.input.as_mut() {
            consume_input(
                mix,
                consumer,
                mix_channels,
                frames,
                self.input_enabled.load(Ordering::Relaxed),
                None,
            );
        }
        if self.channels > mix_channels {
            route_output(data, self.channels, self.output_pair);
        }
        self.analysis_frame_position = self.analysis_frame_position.wrapping_add(frames as u64);
        let render_elapsed = render_start.elapsed();

        self.engine_audio
            .feedback
            .set_active_voices(self.engine.active_voice_count());

        while let Some(feedback) = self.engine.pop_sequencer_feedback() {
            if !self.engine_audio.feedback.push_sequencer_feedback(feedback) {
                break;
            }
        }

        let clock_status = self.engine.midi_clock_status();
        if clock_status != self.last_midi_clock_status
            && self.engine_audio.feedback.push_midi_clock(clock_status)
        {
            self.last_midi_clock_status = clock_status;
        }

        let layer_playback_status = self.engine.playback_status();
        if layer_playback_status != self.last_layer_playback_status
            && self
                .engine_audio
                .feedback
                .push_layer_playback(layer_playback_status)
        {
            self.last_layer_playback_status = layer_playback_status;
        }

        for (index, layer) in [
            synth_core::prophet_rev2::LayerId::A,
            synth_core::prophet_rev2::LayerId::B,
        ]
        .into_iter()
        .enumerate()
        {
            let status = SequencerPlaybackStatus {
                running: self.engine.sequencer_running(layer),
                active_step: self.engine.sequencer_active_step(layer),
            };
            if status != self.last_sequencer_playback[index]
                && self
                    .engine_audio
                    .feedback
                    .push_sequencer_playback(layer, status)
            {
                self.last_sequencer_playback[index] = status;
            }
        }

        if let Some(metrics) =
            self.timing
                .record(callback_start.elapsed(), render_elapsed, deadline)
        {
            self.engine_audio.feedback.push_metrics(metrics);
        }
    }
}

/// Channels of the synth mix: stereo, or mono on a mono device.
fn mix_channel_count(device_channels: usize) -> usize {
    device_channels.min(2)
}

/// Moves the stereo mix at the front of `data` onto channels `(left, right)` of
/// each `channels`-wide device frame and silences the rest. Works backwards so
/// that no frame is overwritten before it has been read.
fn route_output(data: &mut [f32], channels: usize, (left, right): (usize, usize)) {
    for index in (0..data.len() / channels).rev() {
        let (mix_left, mix_right) = (data[index * 2], data[index * 2 + 1]);
        let frame = &mut data[index * channels..(index + 1) * channels];
        frame.fill(0.0);
        frame[left] = mix_left;
        frame[right] = mix_right;
    }
}

#[cfg(test)]
fn capture_synth_channels(data: &[f32], channels: usize, left: &mut [f32], right: &mut [f32]) {
    debug_assert_eq!(left.len(), right.len());
    debug_assert_eq!(data.len(), left.len() * channels);
    for (index, frame) in data.chunks_exact(channels).enumerate() {
        left[index] = frame[0];
        right[index] = frame.get(1).copied().unwrap_or(frame[0]);
    }
}

/// Captures and publishes the full callback without allocating on the audio thread.
/// Output samples are copied before the corresponding input is mixed in.
fn capture_analysis_chunks(
    data: &mut [f32],
    mut input: Option<&mut rtrb::Consumer<f32>>,
    channels: usize,
    block_frames: usize,
    mix_enabled: bool,
    callback_start_frame: u64,
    feedback: &mut crate::engine::SynthEngineFeedback,
) {
    debug_assert_eq!(data.len(), block_frames * channels);
    if let Some(consumer) = input.as_deref_mut() {
        trim_input(consumer, channels, block_frames);
    }

    let mut offset = 0;
    while offset < block_frames {
        let chunk = (block_frames - offset).min(engine::MAX_AUDIO_BUF);
        let mut block = AudioBlock::default();
        let end = offset + chunk;
        block.start_frame = callback_start_frame.wrapping_add(offset as u64);

        for (index, frame) in data[offset * channels..end * channels]
            .chunks_exact_mut(channels)
            .enumerate()
        {
            block.output_left[index] = frame[0];
            block.output_right[index] = frame.get(1).copied().unwrap_or(frame[0]);
            if let Some(consumer) = input.as_deref_mut()
                && consumer.slots() >= channels
            {
                let (left, right) = consume_input_frame(frame, consumer, mix_enabled);
                block.input_left[index] = left;
                block.input_right[index] = right;
            }
        }
        block.len = chunk as u16;
        feedback.push_audio_block(block);
        offset = end;
    }
}

#[cfg(test)]
fn capture_synth_block(data: &[f32], channels: usize) -> AudioBlock {
    let frames = data.len() / channels;
    let mut left = vec![0.0; frames];
    let mut right = vec![0.0; frames];
    capture_synth_channels(data, channels, &mut left, &mut right);
    let mut block = AudioBlock::default();
    let chunk = frames.min(engine::MAX_AUDIO_BUF);
    block.output_left[..chunk].copy_from_slice(&left[..chunk]);
    block.output_right[..chunk].copy_from_slice(&right[..chunk]);
    block.len = chunk as u16;
    block
}

/// Captures one stereo pair of an input device into a ring buffer for the output
/// thread, laid out like the synth mix.
struct InputCapture {
    producer: rtrb::Producer<f32>,
    in_channels: usize,
    left: usize,
    right: usize,
    out_channels: usize,
}

impl InputCapture {
    fn capture(&mut self, data: &[f32]) {
        for frame in data.chunks_exact(self.in_channels) {
            for out in 0..self.out_channels {
                let sample = if out == 0 {
                    frame[self.left]
                } else {
                    frame[self.right]
                };
                let _ = self.producer.push(sample);
            }
        }
    }
}

/// Captures input samples for analysis and optionally mixes them into the output.
///
/// Consumes only whole frames so the ring's read position stays frame-aligned;
/// a partially written frame is left in place until the input callback completes
/// it, preventing permanent left/right channel desync on underrun.
///
/// Because the input and output streams run on independent clocks (and the input
/// stream starts filling the ring before the output stream begins draining it),
/// buffered latency can build up and drift. Before consuming we drop the oldest
/// whole frames beyond a small target so monitoring latency stays low and bounded.
fn consume_input(
    data: &mut [f32],
    consumer: &mut rtrb::Consumer<f32>,
    channels: usize,
    block_frames: usize,
    mix_enabled: bool,
    mut analysis_input: Option<(&mut [f32], &mut [f32])>,
) {
    trim_input(consumer, channels, block_frames);

    for (frame_index, frame) in data.chunks_exact_mut(channels).enumerate() {
        if consumer.slots() < channels {
            break;
        }
        let (input_left, input_right) = consume_input_frame(frame, consumer, mix_enabled);
        if let Some((left, right)) = analysis_input.as_mut()
            && frame_index < left.len()
        {
            left[frame_index] = input_left;
            right[frame_index] = input_right;
        }
    }
}

fn trim_input(consumer: &mut rtrb::Consumer<f32>, channels: usize, block_frames: usize) {
    // Keep at most a couple of output blocks buffered to absorb jitter without
    // accumulating unbounded latency.
    let target_frames = (block_frames * 2).max(1);
    let available_frames = consumer.slots() / channels;
    if available_frames > target_frames {
        let drop_samples = (available_frames - target_frames) * channels;
        for _ in 0..drop_samples {
            if consumer.pop().is_err() {
                break;
            }
        }
    }
}

fn consume_input_frame(
    frame: &mut [f32],
    consumer: &mut rtrb::Consumer<f32>,
    mix_enabled: bool,
) -> (f32, f32) {
    debug_assert!(consumer.slots() >= frame.len());
    let mut input_left = 0.0;
    let mut input_right = None;
    for (channel, sample) in frame.iter_mut().enumerate() {
        if let Ok(input) = consumer.pop() {
            if channel == 0 {
                input_left = input;
            } else if channel == 1 {
                input_right = Some(input);
            }
            if mix_enabled {
                *sample = (*sample + input).clamp(-1.0, 1.0);
            }
        }
    }
    (input_left, input_right.unwrap_or(input_left))
}

/// Accumulates callback/render timing and emits an [`AudioMetrics`] snapshot
/// roughly once per second.
#[derive(Default)]
struct AudioTiming {
    callbacks: u64,
    overruns: u64,
    render_overruns: u64,
    callback_total: Duration,
    render_total: Duration,
    callback_max: Duration,
    render_max: Duration,
    last_report: Option<Instant>,
}

impl AudioTiming {
    fn record(
        &mut self,
        callback_elapsed: Duration,
        render_elapsed: Duration,
        deadline: Duration,
    ) -> Option<AudioMetrics> {
        self.callbacks += 1;
        self.callback_total += callback_elapsed;
        self.render_total += render_elapsed;
        self.callback_max = self.callback_max.max(callback_elapsed);
        self.render_max = self.render_max.max(render_elapsed);

        if callback_elapsed > deadline {
            self.overruns += 1;
        }
        if render_elapsed > deadline {
            self.render_overruns += 1;
        }

        let now = Instant::now();
        let last_report = self.last_report.get_or_insert(now);
        if now.duration_since(*last_report) < Duration::from_secs(1) {
            return None;
        }

        let callbacks = self.callbacks.max(1);
        let metrics = AudioMetrics {
            deadline_ms: deadline.as_secs_f64() * 1_000.0,
            callback_avg_ms: self.callback_total.as_secs_f64() * 1_000.0 / callbacks as f64,
            callback_max_ms: self.callback_max.as_secs_f64() * 1_000.0,
            render_avg_ms: self.render_total.as_secs_f64() * 1_000.0 / callbacks as f64,
            render_max_ms: self.render_max.as_secs_f64() * 1_000.0,
            overruns: self.overruns,
            render_overruns: self.render_overruns,
            callbacks,
        };

        *self = Self {
            last_report: Some(now),
            ..Self::default()
        };

        Some(metrics)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InputCapture, Renderer, capture_analysis_chunks, capture_synth_block, channel_pair,
        channel_pair_count, channel_pair_label, consume_input, route_output,
    };
    use crate::engine;
    use rtrb::RingBuffer;
    use std::time::Instant;
    use synth_core::dsp::{FilterOversampling, FilterType};

    #[test]
    #[ignore = "release-mode diagnostic benchmark"]
    fn analysis_capture_perf() {
        const ITERATIONS: usize = 100_000;
        let data = [0.25_f32; 96];

        let started = Instant::now();
        for _ in 0..ITERATIONS {
            std::hint::black_box(capture_synth_block(&data, 2));
        }
        let enabled = started.elapsed();

        let started = Instant::now();
        for _ in 0..ITERATIONS {
            let capture = false.then(|| capture_synth_block(&data, 2));
            std::hint::black_box(capture);
        }
        let disabled = started.elapsed();
        eprintln!(
            "analysis capture: enabled={:.1}ns/callback disabled={:.1}ns/callback",
            enabled.as_nanos() as f64 / ITERATIONS as f64,
            disabled.as_nanos() as f64 / ITERATIONS as f64,
        );
    }

    #[test]
    fn input_pairs_cover_only_whole_pairs() {
        assert_eq!(channel_pair_count(0), 0);
        assert_eq!(channel_pair_count(1), 1);
        assert_eq!(channel_pair_count(2), 1);
        assert_eq!(channel_pair_count(5), 2);
        assert_eq!(channel_pair_label(0, 1), "1");
        assert_eq!(channel_pair_label(2, 8), "5+6");

        assert_eq!(channel_pair(0, 1), Some((0, 0)));
        assert_eq!(channel_pair(1, 1), None);
        assert_eq!(channel_pair(3, 8), Some((6, 7)));
        assert_eq!(channel_pair(4, 8), None);
        assert_eq!(channel_pair(2, 5), None);
    }

    #[test]
    fn input_capture_takes_the_selected_pair() {
        let frame = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8];

        assert_eq!(captured(&frame, 8, 2, 2), [0.5, 0.6]);
        assert_eq!(captured(&frame, 8, 2, 1), [0.5]);
    }

    #[test]
    fn input_capture_copies_a_mono_device_to_both_sides() {
        assert_eq!(captured(&[0.25], 1, 0, 2), [0.25, 0.25]);
    }

    #[test]
    fn output_routing_moves_the_mix_to_the_selected_pair() {
        let mut data = [0.9_f32; 12];
        data[..4].copy_from_slice(&[0.1, 0.2, 0.3, 0.4]);

        route_output(&mut data, 6, (2, 3));

        assert_eq!(
            data,
            [0.0, 0.0, 0.1, 0.2, 0.0, 0.0, 0.0, 0.0, 0.3, 0.4, 0.0, 0.0]
        );
    }

    #[test]
    fn renderer_plays_only_on_the_selected_output_pair() {
        let (audio, _bridge) = crate::engine::create_synth_engine_bridge(16);
        let (mut producer, consumer) = RingBuffer::<f32>::new(4);
        producer.push(0.25).unwrap();
        producer.push(-0.5).unwrap();
        let mut renderer = Renderer::new(
            audio,
            48_000.0,
            8,
            (4, 5),
            Some(consumer),
            FilterOversampling::Off,
            FilterType::default(),
        )
        .unwrap();
        let mut output = [0.9_f32; 8];

        renderer.render(&mut output);

        assert_eq!(output, [0.0, 0.0, 0.0, 0.0, 0.25, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn input_monitoring_does_not_require_analysis_capture() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(4);
        producer.push(0.25).unwrap();
        producer.push(-0.5).unwrap();
        let mut data = [0.0_f32; 2];

        consume_input(&mut data, &mut consumer, 2, 1, true, None);

        assert_eq!(data, [0.25, -0.5]);
    }

    #[test]
    fn renderer_publishes_audio_blocks_only_while_analysis_is_enabled() {
        let (audio, bridge) = crate::engine::create_synth_engine_bridge(16);
        let mut renderer = Renderer::new(
            audio,
            48_000.0,
            2,
            (0, 1),
            None,
            FilterOversampling::Off,
            FilterType::default(),
        )
        .unwrap();
        let mut output = [0.0_f32; 96];

        renderer.render(&mut output);
        bridge.view.drain_feedback();
        assert!(bridge.view.drain_audio_blocks().is_empty());

        bridge.control.set_analysis_enabled(true);
        renderer.render(&mut output);
        bridge.view.drain_feedback();
        assert_eq!(bridge.view.drain_audio_blocks().len(), 1);
    }

    #[test]
    fn mix_input_only_consumes_whole_frames() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(16);
        for value in [0.1, 0.2, 0.3] {
            producer.push(value).unwrap();
        }

        let mut data = [0.0f32; 8];
        let mut analysis_l = [0.0f32; 4];
        let mut analysis_r = [0.0f32; 4];
        consume_input(
            &mut data,
            &mut consumer,
            2,
            1024,
            true,
            Some((&mut analysis_l, &mut analysis_r)),
        );

        assert_eq!(data, [0.1, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(analysis_l[0], 0.1);
        assert_eq!(analysis_r[0], 0.2);
        assert_eq!(consumer.slots(), 1, "partial frame stays buffered");
    }

    #[test]
    fn mix_input_stays_frame_aligned_across_underrun() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(16);
        producer.push(0.1).unwrap();
        producer.push(0.2).unwrap();
        producer.push(0.3).unwrap();

        let mut first = [0.0f32; 4];
        let mut analysis_l = [0.0f32; 2];
        let mut analysis_r = [0.0f32; 2];
        consume_input(
            &mut first,
            &mut consumer,
            2,
            1024,
            true,
            Some((&mut analysis_l, &mut analysis_r)),
        );
        assert_eq!(first, [0.1, 0.2, 0.0, 0.0]);

        producer.push(0.4).unwrap();
        let mut second = [0.0f32; 4];
        consume_input(
            &mut second,
            &mut consumer,
            2,
            1024,
            true,
            Some((&mut analysis_l, &mut analysis_r)),
        );
        assert_eq!(
            second,
            [0.3, 0.4, 0.0, 0.0],
            "left-channel sample must not shift into the right channel"
        );
    }

    #[test]
    fn mix_input_sums_and_clamps() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(16);
        producer.push(0.8).unwrap();
        producer.push(-2.0).unwrap();

        let mut data = [0.5f32, 0.5];
        let mut analysis_l = [0.0f32; 1];
        let mut analysis_r = [0.0f32; 1];
        consume_input(
            &mut data,
            &mut consumer,
            2,
            1024,
            true,
            Some((&mut analysis_l, &mut analysis_r)),
        );
        assert_eq!(data, [1.0, -1.0]);
    }

    #[test]
    fn mix_input_drops_oldest_excess_to_bound_latency() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(32);
        for i in 0..6 {
            producer.push(i as f32 / 16.0).unwrap();
            producer.push(i as f32 / 16.0 + 1.0 / 32.0).unwrap();
        }

        let mut data = [0.0f32; 4];
        let mut analysis_l = [0.0f32; 2];
        let mut analysis_r = [0.0f32; 2];
        consume_input(
            &mut data,
            &mut consumer,
            2,
            1,
            true,
            Some((&mut analysis_l, &mut analysis_r)),
        );

        assert_eq!(data, [0.25, 0.28125, 0.3125, 0.34375]);
        assert_eq!(consumer.slots(), 0, "no stale frames left buffered");
    }

    #[test]
    fn muted_input_is_captured_without_being_mixed() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(8);
        producer.push(0.25).unwrap();
        producer.push(-0.5).unwrap();

        let mut data = [0.75f32, 0.75];
        let mut analysis_l = [0.0f32; 1];
        let mut analysis_r = [0.0f32; 1];
        consume_input(
            &mut data,
            &mut consumer,
            2,
            1024,
            false,
            Some((&mut analysis_l, &mut analysis_r)),
        );

        assert_eq!(data, [0.75, 0.75]);
        assert_eq!(analysis_l[0], 0.25);
        assert_eq!(analysis_r[0], -0.5);
        assert_eq!(consumer.slots(), 0);
    }

    #[test]
    fn renderer_chunks_callbacks_larger_than_max_audio_buf() {
        let (audio, bridge) = crate::engine::create_synth_engine_bridge(16);
        let mut renderer = Renderer::new(
            audio,
            48_000.0,
            2,
            (0, 1),
            None,
            FilterOversampling::Off,
            FilterType::default(),
        )
        .unwrap();
        bridge.control.set_analysis_enabled(true);

        let frames = engine::MAX_AUDIO_BUF + 200;
        let mut output = vec![0.0_f32; frames * 2];
        for (i, frame) in output.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let sample = (i as f32) * 0.001;
            frame[0] = sample;
            frame[1] = -sample;
        }

        // Render overwrites with silence/synth; just check block count and total frames.
        renderer.render(&mut output);
        bridge.view.drain_feedback();
        let blocks = bridge.view.drain_audio_blocks();
        assert_eq!(blocks.len(), 2);
        let total: usize = blocks.iter().map(|b| b.len as usize).sum();
        assert_eq!(total, frames);
        assert_eq!(blocks[0].len as usize, engine::MAX_AUDIO_BUF);
        assert_eq!(blocks[1].len as usize, 200);
        assert_eq!(blocks[0].start_frame, 0);
        assert_eq!(blocks[1].start_frame, engine::MAX_AUDIO_BUF as u64);
    }

    #[test]
    fn analysis_chunks_preserve_samples_and_positions_across_boundary() {
        let (mut audio, bridge) = crate::engine::create_synth_engine_bridge(16);
        let frames = engine::MAX_AUDIO_BUF + 2;
        let mut output = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            output.extend_from_slice(&[frame as f32, -(frame as f32)]);
        }

        capture_analysis_chunks(
            &mut output,
            None,
            2,
            frames,
            false,
            50_000,
            &mut audio.feedback,
        );

        let blocks = bridge.view.drain_audio_blocks();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].start_frame, 50_000);
        assert_eq!(blocks[1].start_frame, 50_000 + engine::MAX_AUDIO_BUF as u64);
        assert_eq!(
            blocks[0].output_left[engine::MAX_AUDIO_BUF - 1],
            (engine::MAX_AUDIO_BUF - 1) as f32
        );
        assert_eq!(blocks[1].output_left[0], engine::MAX_AUDIO_BUF as f32);
        assert_eq!(
            blocks[1].output_right[1],
            -((engine::MAX_AUDIO_BUF + 1) as f32)
        );
    }

    fn captured(data: &[f32], in_channels: usize, pair: u16, out_channels: usize) -> Vec<f32> {
        let (producer, mut consumer) = RingBuffer::<f32>::new(16);
        let (left, right) = channel_pair(pair, in_channels).unwrap();
        let mut capture = InputCapture {
            producer,
            in_channels,
            left,
            right,
            out_channels,
        };

        capture.capture(data);

        std::iter::from_fn(|| consumer.pop().ok()).collect()
    }
}
