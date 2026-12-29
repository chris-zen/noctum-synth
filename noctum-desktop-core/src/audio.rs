//! Real-time audio via `cpal`.
//!
//! An output stream calls a render closure supplied by the application and
//! mixes in an optional input stream (e.g. for monitoring an external source).
//! Both streams are fully configured and built before either is started, and
//! they share the same sample rate so the input can be summed directly into
//! the output.
//!
//! The host never names the instrument. It is handed two closures: one that
//! produces the audio-thread side of the application each time a session is
//! (re)started, and one that builds the render closure from it once the
//! device's sample rate is known. The render closure is a concrete type passed
//! generically, so the audio callback calls it directly. An instrument starts
//! through [`crate::render`], which adds the input mix, the capture for the
//! analysis and the timing.
//!
//! The file is organised in two parts:
//!   1. **Stream setup** — all the `cpal` device/stream plumbing, in flow order.
//!   2. **Audio-thread processing** — buffer helpers, free of `cpal` types.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SupportedStreamConfig, SupportedStreamConfigRange};
use parking_lot::RwLock;
use rtrb::RingBuffer;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use noctum_parallel::Workgroup;

use crate::audio_workgroup;

/// Stack of the thread that builds the engines. An engine passes through it several
/// times on its way to the callback, which takes more than the default of 2 MB.
pub const AUDIO_THREAD_STACK_BYTES: usize = 32 * 1024 * 1024;

/// How long to wait for `cpal` to switch the device sample rate and build a
/// stream. CoreAudio rate changes can take longer than the default, so give
/// them generous headroom before treating the build as failed.
const STREAM_BUILD_TIMEOUT: Duration = Duration::from_secs(5);
/// Pause after stopping streams or switching the output rate so CoreAudio can
/// settle before input devices (e.g. BlackHole) are opened or started.
const DEVICE_SETTLE_DELAY: Duration = Duration::from_millis(200);
const RECONNECT_INTERVAL: Duration = Duration::from_millis(500);
pub fn log_audio(message: impl AsRef<str>) {
    eprintln!("[audio] {}", message.as_ref());
}

fn wait_for_device_settle() {
    thread::sleep(DEVICE_SETTLE_DELAY);
}

fn describe_config<O>(config: &AudioConfig<O>) -> String {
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

/// Frames in the largest block published for analysis.
pub const MAX_AUDIO_BUF: usize = 1024;

/// Synchronized stereo input and synth-output samples for real-time analysis.
pub struct AudioBlock {
    pub input_left: [f32; MAX_AUDIO_BUF],
    pub input_right: [f32; MAX_AUDIO_BUF],
    pub output_left: [f32; MAX_AUDIO_BUF],
    pub output_right: [f32; MAX_AUDIO_BUF],
    /// Absolute output-stream frame position of the first sample in this block.
    pub start_frame: u64,
    pub len: u16,
}

impl Default for AudioBlock {
    fn default() -> Self {
        Self {
            input_left: [0.0; MAX_AUDIO_BUF],
            input_right: [0.0; MAX_AUDIO_BUF],
            output_left: [0.0; MAX_AUDIO_BUF],
            output_right: [0.0; MAX_AUDIO_BUF],
            start_frame: 0,
            len: 0,
        }
    }
}

// ============================================================================
// Audio manager
// ============================================================================

#[derive(Clone, PartialEq, Eq)]
pub struct AudioConfig<O> {
    pub output_device: Option<String>,
    /// Stereo pair played on the output device; 0 is outputs 1+2.
    pub output_pair: u16,
    pub input_device: Option<String>,
    /// Stereo pair captured from the input device; 0 is inputs 1+2.
    pub input_pair: u16,
    pub sample_rate: Option<u32>,
    /// Choices of the application that the render closure is built from. The
    /// host keeps them with the device settings and hands them back untouched.
    pub options: O,
}

#[derive(Clone, Default)]
pub struct AppliedAudioConfig {
    pub sample_rate: u32,
    pub sample_rate_setting: Option<u32>,
    pub applying: bool,
    pub error: Option<String>,
    pub generation: u64,
}

/// What the application needs to know to build its render closure.
pub struct RenderSetup {
    pub sample_rate: f32,
    /// The macOS workgroup of the thread that will call the render closure, for
    /// render threads of the application's own.
    pub workgroup: Option<Workgroup>,
}

/// One output callback's buffers.
///
/// `data` holds interleaved device frames. The synth mix is stereo (mono on a
/// mono device) and lives at the front of the buffer; after rendering it,
/// [`AudioBuffers::route_output`] spreads it onto the selected output pair.
pub struct AudioBuffers<'a> {
    data: &'a mut [f32],
    channels: usize,
    output_pair: (usize, usize),
    input: Option<&'a mut rtrb::Consumer<f32>>,
}

impl<'a> AudioBuffers<'a> {
    pub fn new(
        data: &'a mut [f32],
        channels: usize,
        output_pair: (usize, usize),
        input: Option<&'a mut rtrb::Consumer<f32>>,
    ) -> Self {
        Self {
            data,
            channels,
            output_pair,
            input,
        }
    }

    /// Frames in this callback.
    pub fn frames(&self) -> usize {
        self.data.len() / self.channels
    }

    /// Channels of the stereo mix: two, or one on a mono device.
    pub fn mix_channels(&self) -> usize {
        mix_channel_count(self.channels)
    }

    /// The synth mix at the front of the buffer, and the captured input if any.
    pub fn mix_and_input(&mut self) -> (&mut [f32], Option<&mut rtrb::Consumer<f32>>) {
        let len = self.frames() * self.mix_channels();
        (&mut self.data[..len], self.input.as_deref_mut())
    }

    /// Moves the mix onto the selected output pair when the device has more
    /// channels than the mix.
    pub fn route_output(&mut self) {
        if self.channels > self.mix_channels() {
            route_output(self.data, self.channels, self.output_pair);
        }
    }
}

pub struct AudioManager<O> {
    request_tx: mpsc::Sender<AudioConfig<O>>,
    applied: Arc<RwLock<AppliedAudioConfig>>,
}

impl<O> Clone for AudioManager<O> {
    fn clone(&self) -> Self {
        Self {
            request_tx: self.request_tx.clone(),
            applied: self.applied.clone(),
        }
    }
}

impl<O: Clone + Send + 'static> AudioManager<O> {
    /// Starts the audio thread.
    ///
    /// `initial_handoff` is the audio-thread side of the application for the
    /// first session. `rebind` produces a fresh one before each later session,
    /// and `build` turns it into the render closure once the device's sample
    /// rate is known. The closure returned by `build` runs on the audio thread.
    pub fn start<S, R, Rebind, Build>(
        initial_handoff: S,
        initial: AudioConfig<O>,
        rebind: Rebind,
        build: Build,
    ) -> Self
    where
        S: Send + 'static,
        R: FnMut(&mut AudioBuffers<'_>) + Send + 'static,
        Rebind: FnMut() -> S + Send + 'static,
        Build: FnMut(S, &RenderSetup, &O) -> Result<R, String> + Send + 'static,
    {
        let (request_tx, request_rx) = mpsc::channel();
        let applied = Arc::new(RwLock::new(AppliedAudioConfig::default()));
        let applied_thread = applied.clone();
        thread::Builder::new()
            .name("audio".into())
            .stack_size(AUDIO_THREAD_STACK_BYTES)
            .spawn(move || {
                run_audio_thread(
                    initial_handoff,
                    rebind,
                    build,
                    initial,
                    request_rx,
                    applied_thread,
                );
            })
            .expect("the system starts the audio thread");
        Self {
            request_tx,
            applied,
        }
    }

    pub fn apply(&self, config: AudioConfig<O>) {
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

#[cfg(feature = "test-support")]
impl<O> AudioManager<O> {
    /// A manager without a device or an audio thread, for tests: who holds the
    /// [`OfflineAudio`] takes the place of both.
    pub fn offline() -> (Self, OfflineAudio<O>) {
        let (request_tx, requests) = mpsc::channel();
        let applied = Arc::new(RwLock::new(AppliedAudioConfig::default()));
        let audio = OfflineAudio {
            requests,
            applied: applied.clone(),
        };
        let manager = Self {
            request_tx,
            applied,
        };
        (manager, audio)
    }
}

/// The other side of an [`AudioManager::offline`].
#[cfg(feature = "test-support")]
pub struct OfflineAudio<O> {
    requests: mpsc::Receiver<AudioConfig<O>>,
    applied: Arc<RwLock<AppliedAudioConfig>>,
}

#[cfg(feature = "test-support")]
impl<O> OfflineAudio<O> {
    /// The oldest configuration that was applied and not taken yet.
    pub fn take_request(&self) -> Option<AudioConfig<O>> {
        self.requests.try_recv().ok()
    }

    /// Makes [`AudioManager::applied`] answer with `applied` from now on. A new
    /// session has a new generation.
    pub fn report(&self, applied: AppliedAudioConfig) {
        *self.applied.write() = applied;
    }
}

#[allow(dead_code)]
struct AudioSession(Option<cpal::Stream>, cpal::Stream);

fn run_audio_thread<O, S, R, Rebind, Build>(
    mut engine_audio: S,
    mut rebind: Rebind,
    mut build: Build,
    initial: AudioConfig<O>,
    request_rx: mpsc::Receiver<AudioConfig<O>>,
    applied: Arc<RwLock<AppliedAudioConfig>>,
) where
    O: Clone + Send + 'static,
    S: Send + 'static,
    R: FnMut(&mut AudioBuffers<'_>) + Send + 'static,
    Rebind: FnMut() -> S + Send + 'static,
    Build: FnMut(S, &RenderSetup, &O) -> Result<R, String> + Send + 'static,
{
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
    match start_session(&host, engine_audio, &initial, &init_options, &mut build) {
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
                engine_audio = rebind();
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
                            &mut build,
                        ) {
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
                                engine_audio = rebind();
                                session_generation.fetch_add(1, Ordering::SeqCst);
                                let rec = options(SessionMode::Recovery, true);
                                match start_session(
                                    &host,
                                    engine_audio,
                                    &last_good_config,
                                    &rec,
                                    &mut build,
                                ) {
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
                                        report_failure(
                                            &applied,
                                            format!("{err}; recovery failed: {recover_err}"),
                                        );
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
                            &mut build,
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
                            }
                            Err(recover_err) => {
                                report_failure(
                                    &applied,
                                    format!("{err}; recovery failed: {recover_err}"),
                                );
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
                            engine_audio = rebind();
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
                                        &mut build,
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
                                            engine_audio = rebind();
                                            session_generation.fetch_add(1, Ordering::SeqCst);
                                            let rec = options(SessionMode::Recovery, true);
                                            match start_session(
                                                &host,
                                                engine_audio,
                                                &last_good_config,
                                                &rec,
                                                &mut build,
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
                                                    report_failure(
                                                        &applied,
                                                        format!(
                                                            "{err}; recovery failed: {recover_err}"
                                                        ),
                                                    );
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
                                        &mut build,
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
                                            report_failure(
                                                &applied,
                                                format!("{err}; recovery failed: {recover_err}"),
                                            );
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            engine_audio = rebind();
                            session_generation.fetch_add(1, Ordering::SeqCst);
                            let rec = options(SessionMode::Recovery, false);
                            match start_session(
                                &host,
                                engine_audio,
                                &last_good_config,
                                &rec,
                                &mut build,
                            ) {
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

/// Records why there is no audio, keeping what else is known of the last session.
fn report_failure(applied: &RwLock<AppliedAudioConfig>, error: String) {
    // One guard: reading inside an assignment to `write()` would deadlock.
    let mut applied = applied.write();
    applied.applying = false;
    applied.error = Some(error);
}

struct SessionInfo {
    sample_rate: u32,
    sample_rate_setting: Option<u32>,
}

fn session_info<O>(_config: &AudioConfig<O>, probed: &ProbedSession) -> SessionInfo {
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

fn effective_config<O: Clone>(config: &AudioConfig<O>, info: &SessionInfo) -> AudioConfig<O> {
    AudioConfig {
        output_device: config.output_device.clone(),
        output_pair: config.output_pair,
        input_device: config.input_device.clone(),
        input_pair: config.input_pair,
        sample_rate: info.sample_rate_setting,
        options: config.options.clone(),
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

fn probe_session<O>(
    host: &cpal::Host,
    config: &AudioConfig<O>,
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

fn start_session<O, S, R>(
    host: &cpal::Host,
    engine_audio: S,
    config: &AudioConfig<O>,
    options: &SessionOptions,
    build: &mut impl FnMut(S, &RenderSetup, &O) -> Result<R, String>,
) -> Result<(AudioSession, SessionInfo), String>
where
    R: FnMut(&mut AudioBuffers<'_>) + Send + 'static,
{
    let probed = probe_session(host, config, options.fallback_allowed)?;
    let session = build_session(host, engine_audio, config, &probed, options, build)?;
    Ok((session, session_info(config, &probed)))
}

fn build_session<O, S, R>(
    host: &cpal::Host,
    engine_audio: S,
    config: &AudioConfig<O>,
    probed: &ProbedSession,
    options: &SessionOptions,
    build: &mut impl FnMut(S, &RenderSetup, &O) -> Result<R, String>,
) -> Result<AudioSession, String>
where
    R: FnMut(&mut AudioBuffers<'_>) + Send + 'static,
{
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

    let render = build(
        engine_audio,
        &RenderSetup {
            sample_rate: output.sample_rate,
            workgroup: audio_workgroup::of_output(&output.device),
        },
        &config.options,
    )?;
    let callback = OutputCallback {
        render,
        channels: output.channels,
        output_pair: output.pair_channels,
        input: input_consumer,
    };
    let output_stream = build_output_stream(
        &output.device,
        output.config,
        callback,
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
                .min_by_key(|config| channel_preference(config.channels()))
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

    let at_default_rate = device
        .supported_output_configs()
        .ok()
        .and_then(|configs| config_nearest_rate(configs, default.sample_rate(), pair));

    at_default_rate.or_else(|| has_pair(default.channels()).then_some(default))
}

/// Picks the F32 config with the channels of stereo pair `pair` that runs
/// closest to `rate`, at exactly `rate` when any config contains it. Devices may
/// list one config per discrete rate, so the rate matters before the channels.
fn config_nearest_rate(
    configs: impl Iterator<Item = SupportedStreamConfigRange>,
    rate: u32,
    pair: u16,
) -> Option<SupportedStreamConfig> {
    configs
        .filter(|config| {
            config.sample_format() == SampleFormat::F32
                && channel_pair(pair, usize::from(config.channels())).is_some()
        })
        .map(|config| {
            let nearest = rate.clamp(config.min_sample_rate(), config.max_sample_rate());
            config.with_sample_rate(nearest)
        })
        .min_by_key(|config| {
            (
                config.sample_rate().abs_diff(rate),
                channel_preference(config.channels()),
            )
        })
}

/// Sort key that prefers stereo, then the smallest channel count.
fn channel_preference(channels: u16) -> u16 {
    if channels == 2 { 0 } else { channels }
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

/// The output stream's callback state: the application's render closure and
/// the device layout it renders into.
struct OutputCallback<R> {
    render: R,
    channels: usize,
    output_pair: (usize, usize),
    input: Option<rtrb::Consumer<f32>>,
}

impl<R: FnMut(&mut AudioBuffers<'_>)> OutputCallback<R> {
    fn fill(&mut self, data: &mut [f32]) {
        let mut buffers =
            AudioBuffers::new(data, self.channels, self.output_pair, self.input.as_mut());
        (self.render)(&mut buffers);
    }
}

/// Builds the output stream, wiring the audio callback to the render closure.
fn build_output_stream<R: FnMut(&mut AudioBuffers<'_>) + Send + 'static>(
    device: &cpal::Device,
    config: SupportedStreamConfig,
    mut callback: OutputCallback<R>,
    disconnected: Arc<AtomicBool>,
    session_generation: Arc<AtomicU64>,
) -> Option<cpal::Stream> {
    let my_gen = session_generation.load(Ordering::SeqCst);
    device
        .build_output_stream(
            config.into(),
            move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| callback.fill(data),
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
    let capacity = MAX_AUDIO_BUF * out_channels * 4;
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

/// Channels of the synth mix: stereo, or mono on a mono device.
pub fn mix_channel_count(device_channels: usize) -> usize {
    device_channels.min(2)
}

/// Moves the stereo mix at the front of `data` onto channels `(left, right)` of
/// each `channels`-wide device frame and silences the rest. Works backwards so
/// that no frame is overwritten before it has been read.
pub fn route_output(data: &mut [f32], channels: usize, (left, right): (usize, usize)) {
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
pub fn capture_analysis_chunks(
    data: &mut [f32],
    mut input: Option<&mut rtrb::Consumer<f32>>,
    channels: usize,
    block_frames: usize,
    mix_enabled: bool,
    callback_start_frame: u64,
    mut publish: impl FnMut(AudioBlock),
) {
    debug_assert_eq!(data.len(), block_frames * channels);
    if let Some(consumer) = input.as_deref_mut() {
        trim_input(consumer, channels, block_frames);
    }

    let mut offset = 0;
    while offset < block_frames {
        let chunk = (block_frames - offset).min(MAX_AUDIO_BUF);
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
        publish(block);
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
    let chunk = frames.min(MAX_AUDIO_BUF);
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
pub fn consume_input(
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

pub fn consume_input_frame(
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

#[cfg(test)]
mod tests {
    use super::{
        AppliedAudioConfig, InputCapture, MAX_AUDIO_BUF, capture_analysis_chunks,
        capture_synth_block, channel_pair, channel_pair_count, channel_pair_label,
        config_nearest_rate, consume_input, report_failure, route_output,
    };
    use cpal::{SampleFormat, SupportedBufferSize, SupportedStreamConfigRange};
    use parking_lot::RwLock;
    use rtrb::RingBuffer;
    use std::{sync::Arc, time::Instant};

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
    fn input_monitoring_does_not_require_analysis_capture() {
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(4);
        producer.push(0.25).unwrap();
        producer.push(-0.5).unwrap();
        let mut data = [0.0_f32; 2];

        consume_input(&mut data, &mut consumer, 2, 1, true, None);

        assert_eq!(data, [0.25, -0.5]);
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
    fn analysis_chunks_preserve_samples_and_positions_across_boundary() {
        let frames = MAX_AUDIO_BUF + 2;
        let mut blocks = Vec::new();
        let mut output = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            output.extend_from_slice(&[frame as f32, -(frame as f32)]);
        }

        capture_analysis_chunks(&mut output, None, 2, frames, false, 50_000, |block| {
            blocks.push(block)
        });

        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].start_frame, 50_000);
        assert_eq!(blocks[1].start_frame, 50_000 + MAX_AUDIO_BUF as u64);
        assert_eq!(
            blocks[0].output_left[MAX_AUDIO_BUF - 1],
            (MAX_AUDIO_BUF - 1) as f32
        );
        assert_eq!(blocks[1].output_left[0], MAX_AUDIO_BUF as f32);
        assert_eq!(blocks[1].output_right[1], -((MAX_AUDIO_BUF + 1) as f32));
    }

    #[test]
    fn default_rate_wins_over_the_first_discrete_rate() {
        let configs = [8_000, 16_000, 44_100, 48_000, 96_000].map(|rate| f32_range(2, rate, rate));

        assert_eq!(nearest(&configs, 48_000), Some((2, 48_000)));
    }

    #[test]
    fn default_rate_is_used_within_a_continuous_range() {
        let configs = [f32_range(2, 8_000, 192_000)];

        assert_eq!(nearest(&configs, 48_000), Some((2, 48_000)));
    }

    #[test]
    fn nearest_rate_is_used_when_no_config_contains_the_default() {
        let discrete = [8_000, 44_100, 96_000].map(|rate| f32_range(2, rate, rate));

        assert_eq!(nearest(&discrete, 48_000), Some((2, 44_100)));
        assert_eq!(
            nearest(&[f32_range(2, 8_000, 32_000)], 48_000),
            Some((2, 32_000))
        );
    }

    #[test]
    fn default_rate_comes_before_stereo_then_fewest_channels() {
        let stereo_elsewhere = [
            f32_range(2, 8_000, 8_000),
            f32_range(8, 48_000, 48_000),
            f32_range(4, 48_000, 48_000),
        ];
        let stereo_at_default = [f32_range(1, 48_000, 48_000), f32_range(2, 48_000, 48_000)];

        assert_eq!(nearest(&stereo_elsewhere, 48_000), Some((4, 48_000)));
        assert_eq!(nearest(&stereo_at_default, 48_000), Some((2, 48_000)));
    }

    /// The channels and rate chosen for the first stereo pair.
    fn nearest(configs: &[SupportedStreamConfigRange], rate: u32) -> Option<(u16, u32)> {
        config_nearest_rate(configs.iter().copied(), rate, 0)
            .map(|config| (config.channels(), config.sample_rate()))
    }

    #[test]
    fn a_failure_is_reported_without_waiting_for_itself() {
        let applied = Arc::new(RwLock::new(AppliedAudioConfig {
            sample_rate: 48_000,
            applying: true,
            generation: 3,
            ..Default::default()
        }));
        let (done, reported) = std::sync::mpsc::channel();
        let shared = applied.clone();
        std::thread::spawn(move || {
            report_failure(&shared, "no device".into());
            let _ = done.send(());
        });
        reported
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the audio thread waits for its own lock");

        let applied = applied.read();
        assert_eq!(applied.error.as_deref(), Some("no device"));
        assert!(!applied.applying);
        assert_eq!((applied.generation, applied.sample_rate), (3, 48_000));
    }

    fn f32_range(channels: u16, min_rate: u32, max_rate: u32) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(
            channels,
            min_rate,
            max_rate,
            SupportedBufferSize::Unknown,
            SampleFormat::F32,
        )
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
