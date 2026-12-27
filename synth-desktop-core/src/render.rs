//! What every instrument needs around its renderer in the audio callback.
//!
//! An instrument implements [`Render`]: it takes what its own queue brought and
//! fills a stereo mix. [`start`] runs it on the audio thread inside a
//! [`HostRenderer`], which captures blocks for the analysis, mixes in the audio
//! input, plays the result on the selected output pair and times the callback.
//! The renderer is a generic parameter, so all calls are direct.
//!
//! The UI holds the [`RenderBridge`]: it switches the input and the capture on
//! and off, and takes the captured blocks and the times. The bridge outlives the
//! audio sessions. Each session gets a [`RenderLink`] with queues of its own, so
//! nothing of an old session shows up in the next one.
//!
//! What goes between the instrument's UI and its engine is not here: the
//! instrument has a queue of its own and hands its end over as the `handoff` of
//! [`start`].

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use parking_lot::Mutex;
use rtrb::RingBuffer;
use serde::{Deserialize, Serialize};

use crate::audio::{
    AudioBlock, AudioBuffers, AudioConfig, AudioManager, RenderSetup, capture_analysis_chunks,
    consume_input,
};

/// Sized for several seconds of typical callbacks, so that a slow frame of the
/// UI leaves no gap in the analysis.
const BLOCK_QUEUE_CAPACITY: usize = 2048;
/// One report a second, for a window that is not drawn for a while.
const METRICS_QUEUE_CAPACITY: usize = 64;
const METRICS_INTERVAL: Duration = Duration::from_secs(1);

/// What the speakers play: the synth, the audio input, both or neither.
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Monitor {
    Off,
    #[default]
    Synth,
    External,
    Both,
}

impl Monitor {
    pub const ALL: [Self; 4] = [Self::Off, Self::Synth, Self::External, Self::Both];

    /// The instrument silences itself: [`HostRenderer`] plays what it renders.
    pub fn synth_muted(self) -> bool {
        matches!(self, Self::Off | Self::External)
    }

    /// For [`RenderBridge::set_input_enabled`].
    pub fn input_enabled(self) -> bool {
        matches!(self, Self::External | Self::Both)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Synth => "Synth",
            Self::External => "Ext",
            Self::Both => "Both",
        }
    }

    pub fn hover_text(self) -> &'static str {
        match self {
            Self::Off => "Play nothing",
            Self::Synth => "Play the synth only",
            Self::External => "Play the audio input only (choose the input device in Settings)",
            Self::Both => {
                "Play the synth and the audio input (choose the input device in Settings)"
            }
        }
    }
}

/// An instrument on the audio thread.
///
/// The three methods run once per callback, in this order. None of them may
/// allocate, free, lock or block. Only [`Self::render`] is in the render time of
/// [`AudioMetrics`]; the others are in the callback time.
pub trait Render {
    /// Gets ready for a callback of `frames` frames: takes the messages that the
    /// UI and MIDI queued.
    fn prepare(&mut self, frames: usize);

    /// Fills `mix`, interleaved frames of `channels` channels: two, or one on a
    /// mono device. What it holds before has no meaning.
    fn render(&mut self, mix: &mut [f32], channels: usize);

    /// Reports to the UI what plays now. The buffer is done by then.
    fn finish(&mut self) {}
}

/// Starts the audio thread with an instrument's renderer in a [`HostRenderer`].
///
/// `handoff`, `rebind` and `build` are those of [`AudioManager::start`], for the
/// instrument's side alone; `host` gets its new queues at the same moments. A
/// session that fails to start drops both, and the one that recovers it gets
/// new ones of both.
pub fn start<O, S, R, Rebind, Build>(
    host: &RenderBridge,
    handoff: S,
    initial: AudioConfig<O>,
    mut rebind: Rebind,
    mut build: Build,
) -> AudioManager<O>
where
    O: Clone + Send + 'static,
    S: Send + 'static,
    R: Render + Send + 'static,
    Rebind: FnMut() -> S + Send + 'static,
    Build: FnMut(S, &RenderSetup, &O) -> Result<R, String> + Send + 'static,
{
    let link = host.rebind();
    let host = host.clone();
    AudioManager::start(
        (link, handoff),
        initial,
        move || (host.rebind(), rebind()),
        move |(link, handoff), setup, options| {
            let instrument = build(handoff, setup, options)?;
            let mut renderer = HostRenderer::new(link, setup.sample_rate, instrument);
            Ok(move |buffers: &mut AudioBuffers<'_>| renderer.fill(buffers))
        },
    )
}

/// The UI's side of the host's part of the callback. Clones share it.
#[derive(Clone)]
pub struct RenderBridge {
    shared: Arc<Shared>,
    received: Arc<Mutex<Received>>,
}

impl RenderBridge {
    /// A bridge without an audio session yet. The input is on and the capture
    /// off until they are set.
    pub fn new() -> Self {
        let (_, blocks) = RingBuffer::new(0);
        let (_, metrics) = RingBuffer::new(0);
        Self {
            shared: Arc::new(Shared {
                input_enabled: AtomicBool::new(true),
                analysis_enabled: AtomicBool::new(false),
                dropped_blocks: AtomicU64::new(0),
            }),
            received: Arc::new(Mutex::new(Received {
                blocks,
                metrics,
                last_metrics: None,
            })),
        }
    }

    /// Makes new queues for a new audio session and returns its end of them.
    /// What is switched on stays on. [`start`] does this by itself.
    pub fn rebind(&self) -> RenderLink {
        let (blocks_sender, blocks) = RingBuffer::new(BLOCK_QUEUE_CAPACITY);
        let (metrics_sender, metrics) = RingBuffer::new(METRICS_QUEUE_CAPACITY);
        {
            let mut received = self.received.lock();
            received.blocks = blocks;
            received.metrics = metrics;
        }
        self.shared.dropped_blocks.store(0, Ordering::Relaxed);
        RenderLink {
            shared: self.shared.clone(),
            blocks: blocks_sender,
            metrics: metrics_sender,
        }
    }

    /// Mixes the audio input into the output, or leaves it out. The analysis
    /// gets it either way.
    pub fn set_input_enabled(&self, enabled: bool) {
        self.shared.input_enabled.store(enabled, Ordering::Relaxed);
    }

    /// Captures blocks only while a view shows them, as that costs the callback
    /// time.
    pub fn set_analysis_enabled(&self, enabled: bool) {
        self.shared
            .analysis_enabled
            .store(enabled, Ordering::Relaxed);
    }

    /// The blocks captured since the last call, oldest first. Call it every
    /// frame, also while the capture is off, to leave no old ones behind.
    pub fn drain_audio_blocks(&self) -> VecDeque<AudioBlock> {
        let mut blocks = VecDeque::new();
        let mut received = self.received.lock();
        while let Ok(block) = received.blocks.pop() {
            blocks.push_back(block);
        }
        let dropped = self.shared.dropped_blocks.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            eprintln!("analysis audio: dropped {dropped} block(s) (UI drain behind realtime)");
        }
        blocks
    }

    /// The last report of the callback's times, `None` before the first. It
    /// stays while no audio runs.
    pub fn metrics(&self) -> Option<AudioMetrics> {
        let mut received = self.received.lock();
        while let Ok(metrics) = received.metrics.pop() {
            received.last_metrics = Some(metrics);
        }
        received.last_metrics
    }
}

impl Default for RenderBridge {
    fn default() -> Self {
        Self::new()
    }
}

/// Seen by both sides, and by every session.
struct Shared {
    input_enabled: AtomicBool,
    analysis_enabled: AtomicBool,
    /// Blocks that found the queue full.
    dropped_blocks: AtomicU64,
}

/// The UI's ends of the current session's queues.
struct Received {
    blocks: rtrb::Consumer<AudioBlock>,
    metrics: rtrb::Consumer<AudioMetrics>,
    last_metrics: Option<AudioMetrics>,
}

/// The audio thread's side of a [`RenderBridge`], for one session.
pub struct RenderLink {
    shared: Arc<Shared>,
    blocks: rtrb::Producer<AudioBlock>,
    metrics: rtrb::Producer<AudioMetrics>,
}

/// An instrument's renderer with the host's part of the callback around it.
pub struct HostRenderer<R> {
    link: RenderLink,
    instrument: R,
    sample_rate: f32,
    timing: AudioTiming,
    /// Frames played since the session started.
    frame_position: u64,
}

impl<R: Render> HostRenderer<R> {
    pub fn new(link: RenderLink, sample_rate: f32, instrument: R) -> Self {
        Self {
            link,
            instrument,
            sample_rate,
            timing: AudioTiming::default(),
            frame_position: 0,
        }
    }

    /// Fills the buffer of one callback. Allocates, frees and locks nothing.
    pub fn fill(&mut self, buffers: &mut AudioBuffers<'_>) {
        let callback_start = Instant::now();
        let frames = buffers.frames();
        let deadline = Duration::from_secs_f64(frames as f64 / self.sample_rate as f64);

        self.instrument.prepare(frames);

        let render_start = Instant::now();
        // The mix is rendered at the front of the buffer, then spread onto the
        // device's channels.
        let mix_channels = buffers.mix_channels();
        let (mix, input) = buffers.mix_and_input();
        self.instrument.render(mix, mix_channels);
        let shared = &self.link.shared;
        let input_enabled = shared.input_enabled.load(Ordering::Relaxed);
        if shared.analysis_enabled.load(Ordering::Relaxed) {
            capture_analysis_chunks(
                mix,
                input,
                mix_channels,
                frames,
                input_enabled,
                self.frame_position,
                |block| {
                    if self.link.blocks.push(block).is_err() {
                        shared.dropped_blocks.fetch_add(1, Ordering::Relaxed);
                    }
                },
            );
        } else if let Some(consumer) = input {
            consume_input(mix, consumer, mix_channels, frames, input_enabled, None);
        }
        buffers.route_output();
        self.frame_position = self.frame_position.wrapping_add(frames as u64);
        let render_elapsed = render_start.elapsed();

        self.instrument.finish();

        if let Some(metrics) =
            self.timing
                .record(callback_start.elapsed(), render_elapsed, deadline)
        {
            // A UI that takes none keeps the report it has.
            let _ = self.link.metrics.push(metrics);
        }
    }
}

/// Times of the callbacks in about one second.
#[derive(Clone, Copy, Default)]
pub struct AudioMetrics {
    /// How long the audio of the last callback plays.
    pub deadline_ms: f64,
    /// The whole callback, with the messages and reports of the instrument.
    pub callback_avg_ms: f64,
    pub callback_max_ms: f64,
    /// The instrument's audio, the input mix, the capture and the routing.
    pub render_avg_ms: f64,
    pub render_max_ms: f64,
    /// Callbacks that took longer than their deadline.
    pub overruns: u64,
    /// Those whose render time alone did.
    pub render_overruns: u64,
    pub callbacks: u64,
}

/// Adds up the times of the callbacks until the next [`AudioMetrics`].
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
        if now.duration_since(*last_report) < METRICS_INTERVAL {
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
    use std::{thread::sleep, time::Duration};

    use rtrb::RingBuffer;

    use crate::{
        audio::{AudioBuffers, MAX_AUDIO_BUF},
        render::{HostRenderer, METRICS_INTERVAL, Monitor, Render, RenderBridge},
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    #[test]
    fn each_choice_selects_its_sources() {
        for (monitor, synth_muted, input_enabled) in [
            (Monitor::Off, true, false),
            (Monitor::Synth, false, false),
            (Monitor::External, true, true),
            (Monitor::Both, false, true),
        ] {
            assert_eq!(monitor.synth_muted(), synth_muted, "{monitor:?}");
            assert_eq!(monitor.input_enabled(), input_enabled, "{monitor:?}");
        }
    }

    #[test]
    fn a_callback_prepares_renders_and_finishes_in_that_order() {
        let mut renderer = renderer(&RenderBridge::new(), Fake::default());
        fill(&mut renderer, &mut [0.0; 128]);
        fill(&mut renderer, &mut [0.0; 32]);
        assert_eq!(
            renderer.instrument.calls,
            [
                "prepare 64",
                "render 128 of 2",
                "finish",
                "prepare 16",
                "render 32 of 2",
                "finish"
            ]
        );
    }

    #[test]
    fn a_mono_device_gets_a_mono_mix() {
        let mut renderer = renderer(&RenderBridge::new(), Fake::playing(0.5));
        let mut output = [0.0; 16];
        renderer.fill(&mut AudioBuffers::new(&mut output, 1, (0, 0), None));
        assert_eq!(
            renderer.instrument.calls,
            ["prepare 16", "render 16 of 1", "finish"]
        );
        assert_eq!(output, [0.5; 16]);
    }

    #[test]
    fn synth_and_input_play_only_on_the_selected_output_pair() {
        let (mut producer, mut input) = RingBuffer::<f32>::new(4);
        producer.push(0.25).unwrap();
        producer.push(-0.5).unwrap();
        let mut renderer = renderer(&RenderBridge::new(), Fake::playing(0.125));
        let mut output = [0.9_f32; 8];

        renderer.fill(&mut AudioBuffers::new(
            &mut output,
            8,
            (4, 5),
            Some(&mut input),
        ));

        assert_eq!(output, [0.0, 0.0, 0.0, 0.0, 0.375, -0.375, 0.0, 0.0]);
    }

    #[test]
    fn the_input_is_left_out_of_the_output_but_not_of_the_analysis() {
        for analysis in [false, true] {
            let (mut producer, mut input) = RingBuffer::<f32>::new(4);
            producer.push(0.25).unwrap();
            producer.push(-0.5).unwrap();
            let bridge = RenderBridge::new();
            bridge.set_input_enabled(false);
            bridge.set_analysis_enabled(analysis);
            let mut renderer = renderer(&bridge, Fake::playing(0.125));
            let mut output = [0.0_f32; 2];

            renderer.fill(&mut AudioBuffers::new(
                &mut output,
                2,
                (0, 1),
                Some(&mut input),
            ));

            assert_eq!(output, [0.125, 0.125]);
            assert_eq!(input.slots(), 0, "it would play late once it is on");
            let blocks = bridge.drain_audio_blocks();
            assert_eq!(blocks.len(), usize::from(analysis));
            if let Some(block) = blocks.front() {
                assert_eq!((block.input_left[0], block.input_right[0]), (0.25, -0.5));
                assert_eq!(
                    (block.output_left[0], block.output_right[0]),
                    (0.125, 0.125)
                );
            }
        }
    }

    #[test]
    fn blocks_are_captured_only_while_analysis_is_enabled() {
        let bridge = RenderBridge::new();
        let mut renderer = renderer(&bridge, Fake::default());
        let mut output = [0.0_f32; 96];

        fill(&mut renderer, &mut output);
        assert!(bridge.drain_audio_blocks().is_empty());

        bridge.set_analysis_enabled(true);
        fill(&mut renderer, &mut output);
        let blocks = bridge.drain_audio_blocks();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].start_frame, 48, "it counts what was not captured");
    }

    #[test]
    fn callbacks_larger_than_a_block_are_captured_in_several() {
        let bridge = RenderBridge::new();
        let mut renderer = renderer(&bridge, Fake::default());
        bridge.set_analysis_enabled(true);

        let frames = MAX_AUDIO_BUF + 200;
        fill(&mut renderer, &mut vec![0.0_f32; frames * 2]);
        let blocks = bridge.drain_audio_blocks();
        assert_eq!(blocks.len(), 2);
        let total: usize = blocks.iter().map(|b| b.len as usize).sum();
        assert_eq!(total, frames);
        assert_eq!(blocks[0].len as usize, MAX_AUDIO_BUF);
        assert_eq!(blocks[1].len as usize, 200);
        assert_eq!(blocks[0].start_frame, 0);
        assert_eq!(blocks[1].start_frame, MAX_AUDIO_BUF as u64);
    }

    #[test]
    fn a_new_session_keeps_the_switches_and_drops_old_blocks() {
        let bridge = RenderBridge::new();
        bridge.set_analysis_enabled(true);
        bridge.set_input_enabled(false);
        let mut old = renderer(&bridge, Fake::playing(0.1));
        fill(&mut old, &mut [0.0; 32]);

        // The link of a session that fails to start is dropped unused.
        drop(old);
        drop(bridge.rebind());
        let mut recovered = renderer(&bridge, Fake::playing(0.2));
        let (mut producer, mut input) = RingBuffer::<f32>::new(2);
        producer.push(0.5).unwrap();
        producer.push(0.5).unwrap();
        let mut output = [0.0; 2];
        recovered.fill(&mut AudioBuffers::new(
            &mut output,
            2,
            (0, 1),
            Some(&mut input),
        ));

        assert_eq!(output, [0.2, 0.2], "the input is still off");
        let blocks = bridge.drain_audio_blocks();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].output_left[0], 0.2);
        assert_eq!(blocks[0].start_frame, 0);
    }

    #[test]
    fn only_rendering_counts_as_render_time() {
        const PAUSE: Duration = Duration::from_millis(5);
        let pauses = |prepare, render, finish| Fake {
            pauses: [prepare, render, finish],
            ..Fake::default()
        };
        let mut output = [0.0; 96];

        let mut outside = renderer(&RenderBridge::new(), pauses(PAUSE, Duration::ZERO, PAUSE));
        fill(&mut outside, &mut output);
        assert!(outside.timing.callback_total >= outside.timing.render_total + PAUSE * 2);

        let mut inside = renderer(
            &RenderBridge::new(),
            pauses(Duration::ZERO, PAUSE, Duration::ZERO),
        );
        fill(&mut inside, &mut output);
        assert!(inside.timing.render_total >= PAUSE);
        assert!(inside.timing.callback_total >= inside.timing.render_total);
    }

    #[test]
    fn times_are_reported_every_second_and_stay_after_the_session() {
        let bridge = RenderBridge::new();
        let mut renderer = renderer(&bridge, Fake::default());
        fill(&mut renderer, &mut [0.0; 96]);
        assert!(bridge.metrics().is_none());

        sleep(METRICS_INTERVAL);
        fill(&mut renderer, &mut [0.0; 96]);
        let metrics = bridge.metrics().unwrap();
        assert_eq!(metrics.callbacks, 2);
        assert_eq!(metrics.deadline_ms, 1.0);

        drop(renderer);
        let _link = bridge.rebind();
        assert_eq!(bridge.metrics().unwrap().callbacks, 2);
    }

    /// Plays one level, and notes how it was called.
    #[derive(Default)]
    struct Fake {
        level: f32,
        /// Time spent in each of the three calls.
        pauses: [Duration; 3],
        calls: Vec<String>,
    }

    impl Fake {
        fn playing(level: f32) -> Self {
            Self {
                level,
                ..Self::default()
            }
        }
    }

    impl Render for Fake {
        fn prepare(&mut self, frames: usize) {
            self.calls.push(format!("prepare {frames}"));
            sleep(self.pauses[0]);
        }

        fn render(&mut self, mix: &mut [f32], channels: usize) {
            self.calls
                .push(format!("render {} of {channels}", mix.len()));
            mix.fill(self.level);
            sleep(self.pauses[1]);
        }

        fn finish(&mut self) {
            self.calls.push("finish".to_owned());
            sleep(self.pauses[2]);
        }
    }

    fn renderer(bridge: &RenderBridge, instrument: Fake) -> HostRenderer<Fake> {
        HostRenderer::new(bridge.rebind(), SAMPLE_RATE, instrument)
    }

    fn fill(renderer: &mut HostRenderer<Fake>, output: &mut [f32]) {
        renderer.fill(&mut AudioBuffers::new(output, 2, (0, 1), None));
    }
}
