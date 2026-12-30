use std::env;
use std::io::{self, Write};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use alsa::pcm::{Access, Format, HwParams, PCM, State};
use alsa::{Direction, ValueOr};
use noctum::settings::host;
use noctum::{
    audio_threads,
    instrument::{self, InstrumentKind},
    output::{AudioOutput, audio_output, set_audio_output},
    oversampling,
    panel::{
        self,
        any::AnyPanel,
        display::{Companion, Links},
    },
    programs::{PROGRAM_STACK_BYTES, Programs},
    realtime, selkie,
    settings::{
        Mini, midi as midi_settings,
        pages::{CHANNEL, MIDI, pages},
        store::Store,
    },
};
use noctum_core::{
    VOICE_PACKS, VOICES_PER_BLOCK, jobs::PhasedEngine, midi::MidiChannel, sequencer::PatternBank,
};
use noctum_hesper::instrument::{
    ControlMessage, GlobalParam, LayerId, LayerMode, LayerTarget, Patch, Program, ProgramPatterns,
    SynthWithMemory, master_volume_from_step,
};
use noctum_hesper_panel::{
    Host, PatchMirror, UiStatus,
    ui::{
        mirror::Feed,
        nav::{Input, Instrument},
        pattern::Playback,
        settings::{PageSpec, SettingChange},
    },
};
use noctum_parallel::{PoolConfig, WorkerPool};
use noctum_protocol::link::Change;
use noctum_selkie_panel::PatchMirror as SelkieMirror;

mod link;
mod midi;
mod rack;

use rack::{Playing, Rack};

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u32 = 2;
const DEFAULT_PERIOD_FRAMES: u32 = 512;
const DEFAULT_BUFFER_PERIODS: u32 = 3;
const GADGET_DEVICES: [&str; 2] = ["hw:UAC2Gadget,0", "plughw:UAC2Gadget,0"];
const OUTPUT_RETRY: Duration = Duration::from_secs(1);
/// How long after a change the patch is kept for the next start, at the most
/// once in that time.
const KEEP_AFTER: Duration = Duration::from_secs(2);
const ENGINE_STACK_BYTES: usize = 16 * 1024 * 1024;

const RPI_VOICE_PACKS: usize = VOICE_PACKS;
const RPI_LAYERS: usize = 2;

type Engine = SynthWithMemory<Box<[f32]>, RPI_VOICE_PACKS, RPI_LAYERS, Box<ProgramPatterns>>;

pub(crate) enum AudioCommand {
    Control(ControlMessage),
    /// A message that came in on a MIDI channel.
    OnChannel(MidiChannel, ControlMessage),
    /// A patch from outside, as a MIDI edit buffer or the init patch: it is
    /// not a stored program.
    Patch(Loaded),
    /// A stored program: it plays and is the one the screen marks.
    Program {
        bank: u8,
        program: u8,
        contents: Loaded,
    },
    /// Layer A of a stored program, for one layer: the other one stays.
    LayerProgram {
        layer: LayerId,
        contents: Loaded,
    },
    /// Store the patch that plays as this program.
    Save {
        bank: u8,
        program: u8,
    },
    /// Send back the patch that plays, with its patterns.
    Dump(mpsc::SyncSender<Program>),
    /// As [`Self::Dump`], for Selkie's sound.
    SelkieDump(mpsc::SyncSender<(selkie::programs::Loaded, PatternBank)>),
    /// For Selkie; all the others are Hesper's.
    Selkie(selkie::Command),
}

/// A program on its way to the audio thread, made elsewhere: copying patterns
/// takes that thread too long.
pub(crate) struct Loaded {
    patch: Box<Patch>,
    patterns: Box<ProgramPatterns>,
    /// For [`Programs::play`] or [`Programs::play_layer`].
    copy: Box<ProgramPatterns>,
}

impl Loaded {
    /// A program of which only layer A is to be loaded, into one layer.
    fn for_layer(mut program: Program) -> Self {
        // The engine must free and allocate no memory for them.
        program.patterns.layer_b.clear();
        program.patterns.reserve();
        program.into()
    }
}

impl From<Program> for Loaded {
    fn from(program: Program) -> Self {
        let Program { patch, patterns } = program;
        Self {
            patch: Box::new(patch),
            copy: Box::new(patterns.clone()),
            patterns: Box::new(patterns),
        }
    }
}

pub(crate) static RUNNING: AtomicBool = AtomicBool::new(true);

/// What the front panel follows: the audio thread writes them and the panel
/// reads them. The MIDI thread reports its activity here too.
pub(crate) static UI: UiStatus = UiStatus::new();
static MIRROR: PatchMirror = PatchMirror::new();
static SELKIE_MIRROR: SelkieMirror = SelkieMirror::new();

/// The status bar's title.
const PANEL_TITLE: &str = "MINI";

fn main() {
    // The images with one physical output keep that route even if toggled.
    let platform = env::var("NOCTUM_PLATFORM").ok();
    let only_output = match platform.as_deref() {
        Some("zero2") => Some(AudioOutput::Usb),
        Some("rpi3") => Some(AudioOutput::Onboard),
        _ => None,
    };
    let requested_output = env::var("NOCTUM_AUDIO_OUTPUT").ok();
    // What the player chose from the front panel beats the image's default.
    let mini = Mini::new(Store::from_env(), only_output);
    set_audio_output(
        only_output
            .or_else(|| mini.stored_output())
            .or_else(|| requested_output.as_deref().and_then(AudioOutput::parse))
            .unwrap_or(AudioOutput::Onboard),
    );
    // The audio thread starts at the level the panel shows.
    if let Some(step) = mini.stored_volume() {
        UI.observe(GlobalParam::MasterVolume(master_volume_from_step(step)));
    }
    // The screen starts on the instrument that will play.
    instrument::set_active(instrument::selected());
    install_signal_handlers(only_output.is_none());
    // Threads start on the core of their parent: everything but the audio
    // threads stays on the I/O core, and those move to their own.
    let audio_cpu = realtime::cpu_from_env("NOCTUM_AUDIO_CPU", realtime::DEFAULT_AUDIO_CPU);
    let io_cpu = realtime::cpu_from_env("NOCTUM_IO_CPU", realtime::DEFAULT_IO_CPU);
    if audio_cpu.is_some() && audio_cpu == io_cpu {
        eprintln!(
            "noctum: audio and I/O threads share core {}",
            audio_cpu.unwrap()
        );
    }
    realtime::pin_current_thread(io_cpu, "main and I/O threads");

    let audio_device = env::var("NOCTUM_AUDIO_DEVICE")
        .ok()
        .filter(|d| !d.is_empty());
    let midi_device = env::var("NOCTUM_MIDI_DEVICE").ok();
    let period_frames = env::var("NOCTUM_PERIOD_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_PERIOD_FRAMES);
    let buffer_periods = env::var("NOCTUM_BUFFER_PERIODS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_BUFFER_PERIODS);

    eprintln!(
        "noctum: audio={}/{:?} midi={} period={period_frames} rate={SAMPLE_RATE}",
        audio_device.as_deref().unwrap_or("auto"),
        audio_output(),
        midi_device.as_deref().unwrap_or("auto")
    );
    let _ = io::stderr().flush();

    let (control_tx, control_rx) = mpsc::sync_channel::<AudioCommand>(256);

    let programs = Programs::from_env();
    // Beside Hesper's, in a directory of its own.
    let selkie_dir = programs.dir().join("selkie");
    // Where older builds kept them.
    let older = programs.dir().join("chimera");
    if older.exists()
        && !selkie_dir.exists()
        && let Err(error) = std::fs::rename(&older, &selkie_dir)
    {
        eprintln!("noctum: cannot rename {}: {error}", older.display());
    }
    let selkie_programs = selkie::Programs::open(selkie_dir);
    // What the panel changes, for a host that listens.
    let (changes_tx, changes_rx) = mpsc::sync_channel(64);
    let panel_inputs = start_panel(
        changes_tx,
        control_tx.clone(),
        mini,
        programs.clone(),
        selkie_programs.clone(),
    );
    // Noctum Remote: a controller standing in for the encoders.
    let remote = panel_inputs.map(|inputs| {
        let own = inputs.clone();
        thread::Builder::new()
            .name("noctum-remote".into())
            .spawn(move || midi::run_remote_loop(own))
            .expect("spawn remote thread");
        midi::RemoteLink::new(inputs)
    });

    let midi_tx = control_tx;
    let midi_programs = programs.clone();
    let midi_selkie_programs = selkie_programs.clone();
    thread::Builder::new()
        .name("noctum-midi".into())
        .stack_size(PROGRAM_STACK_BYTES)
        .spawn(move || {
            if let Err(err) = midi::run_midi_loop(
                midi_device.as_deref(),
                midi_tx,
                remote,
                &midi_programs,
                midi_selkie_programs,
                changes_rx,
            ) {
                eprintln!("noctum: midi thread exited: {err}");
                let _ = io::stderr().flush();
            }
        })
        .expect("spawn midi thread");

    let audio_result = thread::Builder::new()
        .name("noctum-audio".into())
        .stack_size(ENGINE_STACK_BYTES)
        .spawn(move || {
            let pool = audio_threads::enter_conductor(audio_threads::threads_from_env());
            run_audio_loop(
                &pool,
                audio_device.as_deref(),
                period_frames,
                buffer_periods,
                control_rx,
                programs,
                selkie_programs,
            )
        })
        .expect("spawn audio thread")
        .join();

    match audio_result {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            eprintln!("noctum: audio error: {err}");
            let _ = io::stderr().flush();
            process::exit(1);
        }
        Err(_) => {
            eprintln!("noctum: audio thread panicked");
            let _ = io::stderr().flush();
            process::exit(1);
        }
    }
}

/// Starts the front panel if the board has one. The synth plays without it.
/// Returns where to send the panel inputs that do not come from the encoders.
fn start_panel(
    changes: mpsc::SyncSender<link::Told>,
    controls: mpsc::SyncSender<AudioCommand>,
    mini: Mini,
    programs: Programs,
    selkie: selkie::Programs,
) -> Option<mpsc::Sender<Input>> {
    let settings = match panel::Settings::from_env() {
        Ok(Some(settings)) => settings,
        Ok(None) => return None,
        Err(message) => {
            eprintln!("noctum: front panel not started: {message}");
            return None;
        }
    };
    let instrument = Instrument {
        voices: VOICES_PER_BLOCK * VOICE_PACKS,
        layers: RPI_LAYERS,
    };
    let links = Links {
        status: &UI,
        mirror: &MIRROR,
        selkie_mirror: &SELKIE_MIRROR,
        active: instrument::active,
    };
    match panel::spawn(
        &settings,
        PANEL_TITLE,
        instrument,
        links,
        PanelHost {
            controls,
            mini,
            programs,
            selkie,
            shown: instrument::active(),
            edit_layer: 0,
            changes,
        },
    ) {
        Ok(inputs) => {
            eprintln!(
                "noctum: front panel on {} at {} Hz",
                settings.spi.display(),
                settings.spi_hz
            );
            Some(inputs)
        }
        Err(error) => {
            eprintln!("noctum: front panel not started: {error}");
            None
        }
    }
}

/// Carries out what the front panel asks of the synth.
struct PanelHost {
    controls: mpsc::SyncSender<AudioCommand>,
    mini: Mini,
    programs: Programs,
    selkie: selkie::Programs,
    /// Whose panel shows, and so whose the requests are.
    shown: InstrumentKind,
    /// The layer the panel's knobs turn, and where their changes are told.
    edit_layer: u8,
    changes: mpsc::SyncSender<link::Told>,
}

impl PanelHost {
    /// Tells a host that the edit buffer is another program now.
    fn replaced(&self) {
        let told = (link::id(self.shown) as u8, Change::Program);
        let _ = self.changes.try_send(told);
    }

    fn send(&self, command: AudioCommand, what: &str) -> bool {
        let accepted = self.controls.try_send(command).is_ok();
        if !accepted {
            eprintln!("noctum: front panel {what} dropped: queue full");
        }
        accepted
    }

    fn send_selkie(&self, command: selkie::Command, what: &str) -> bool {
        self.send(AudioCommand::Selkie(command), what)
    }
}

impl Host for PanelHost {
    fn control(&mut self, command: ControlMessage) -> bool {
        if let ControlMessage::SetEditLayer(layer) = command {
            self.edit_layer = layer.0;
        }
        if let Some(told) = link::told(self.shown, &command, self.edit_layer) {
            let _ = self.changes.try_send(told);
        }
        match self.shown {
            InstrumentKind::Hesper => self.send(AudioCommand::Control(command), "control"),
            InstrumentKind::Selkie => {
                self.send_selkie(selkie::Command::Control(command), "control")
            }
        }
    }

    fn load_program(&mut self, bank: u8, program: u8) -> bool {
        // Told ahead: the host asks for it only after this has been queued.
        self.replaced();
        if self.shown == InstrumentKind::Selkie {
            return match self.selkie.load(bank, program) {
                Ok(contents) => self.send_selkie(
                    selkie::Command::Program {
                        bank,
                        program,
                        contents,
                    },
                    "program load",
                ),
                Err(error) => {
                    eprintln!(
                        "noctum: cannot load Selkie bank {} program {}: {error}",
                        u16::from(bank) + 1,
                        u16::from(program) + 1
                    );
                    false
                }
            };
        }
        match self.programs.load(bank, program) {
            Ok(contents) => self.send(
                AudioCommand::Program {
                    bank,
                    program,
                    contents: contents.into(),
                },
                "program load",
            ),
            Err(error) => {
                eprintln!(
                    "noctum: cannot load bank {} program {}: {error}",
                    u16::from(bank) + 1,
                    u16::from(program) + 1
                );
                false
            }
        }
    }

    fn save_program(&mut self, bank: u8, program: u8) -> bool {
        match self.shown {
            InstrumentKind::Hesper => {
                self.send(AudioCommand::Save { bank, program }, "program save")
            }
            // The factory's are read-only.
            InstrumentKind::Selkie => {
                bank == selkie::programs::USER_BANK
                    && self.send_selkie(selkie::Command::Save { slot: program }, "program save")
            }
        }
    }

    fn init_patch(&mut self) -> bool {
        self.replaced();
        match self.shown {
            InstrumentKind::Hesper => self.send(
                AudioCommand::Patch(Program::from(Patch::default()).into()),
                "init patch",
            ),
            InstrumentKind::Selkie => {
                self.selkie.play_init();
                self.send_selkie(selkie::Command::Init, "init patch")
            }
        }
    }

    fn set_midi_channel(&mut self, channel: u8) -> bool {
        self.mini.change(SettingChange {
            page: MIDI,
            item: CHANNEL,
            value: channel,
        })
    }

    fn setting(&mut self, change: SettingChange) -> bool {
        self.mini.change(change)
    }
}

impl Companion for PanelHost {
    fn pages(&self, kind: InstrumentKind) -> &'static [PageSpec] {
        pages(kind)
    }

    fn show(&mut self, kind: InstrumentKind) {
        self.shown = kind;
        self.mini.panel_changed();
    }

    fn program_actions(&self) -> bool {
        true
    }

    fn refresh(&mut self, panel: &mut AnyPanel) {
        for setting in host::take_asked() {
            self.mini.apply(setting);
        }
        self.mini.refresh(panel);
        self.mini.keep_volume(UI.master_volume(), Instant::now());
        // What was stored since: a dump over MIDI marks the program that plays
        // as changed, and the names in view are read again.
        while let Some(change) = self.programs.next_change() {
            if self.shown == InstrumentKind::Hesper {
                if !change.from_panel {
                    UI.stored_over(change.bank, change.program);
                }
                panel.forget_name(change.bank, change.program);
            }
        }
        while let Some(slot) = self.selkie.next_change() {
            if self.shown == InstrumentKind::Selkie {
                panel.forget_name(selkie::programs::USER_BANK, slot);
            }
        }
        while let Some((bank, program)) = panel.missing_name() {
            let name = match self.shown {
                InstrumentKind::Hesper => self.programs.name(bank, program).as_str().to_owned(),
                InstrumentKind::Selkie => self.selkie.name(bank, program).as_str().to_owned(),
            };
            panel.set_name(bank, program, &name);
        }
    }
}

/// Converts engine output to the PCM's sample format and writes one period.
struct PeriodWriter {
    i16_buf: Vec<i16>,
    i32_buf: Vec<i32>,
    bytes: Vec<u8>,
}

impl PeriodWriter {
    fn new(samples: usize) -> Self {
        Self {
            i16_buf: vec![0; samples],
            i32_buf: vec![0; samples],
            bytes: vec![0; samples * 3],
        }
    }

    fn write(&mut self, pcm: &PCM, format: Format, float_buf: &[f32]) -> Result<usize, String> {
        let result = match format {
            Format::S16LE => {
                for (dst, sample) in self.i16_buf.iter_mut().zip(float_buf) {
                    *dst = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
                pcm.io_i16()
                    .map_err(|err| format!("pcm io i16: {err}"))?
                    .writei(&self.i16_buf)
            }
            Format::S243LE => {
                for (i, sample) in float_buf.iter().enumerate() {
                    let v = (sample.clamp(-1.0, 1.0) * 8_388_607.0) as i32;
                    let o = i * 3;
                    self.bytes[o] = (v & 0xff) as u8;
                    self.bytes[o + 1] = ((v >> 8) & 0xff) as u8;
                    self.bytes[o + 2] = ((v >> 16) & 0xff) as u8;
                }
                pcm.io_bytes().writei(&self.bytes)
            }
            Format::S32LE => {
                for (dst, sample) in self.i32_buf.iter_mut().zip(float_buf) {
                    *dst = (sample.clamp(-1.0, 1.0) * 2_147_483_647.0) as i32;
                }
                pcm.io_i32()
                    .map_err(|err| format!("pcm io i32: {err}"))?
                    .writei(&self.i32_buf)
            }
            other => return Err(format!("unsupported PCM format {other}")),
        };
        result.map_err(|err| format!("errno={} {err}", err.errno()))
    }
}

fn errno_of(msg: &str) -> Option<i32> {
    msg.strip_prefix("errno=")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Whether the PCM takes a period within `patience`. An error counts as yes, for
/// the write to tell what it is.
fn has_room(pcm: &PCM, patience: Duration) -> bool {
    pcm.wait(Some(patience.as_millis() as u32)).unwrap_or(true)
}

/// An open playback PCM and which output it is.
struct Sink {
    pcm: PCM,
    format: Format,
    kind: AudioOutput,
}

/// Fade length when switching outputs, ~21 ms at 48 kHz.
const FADE_FRAMES: f32 = 1024.0;

/// Moves `gain` toward `target` one frame at a time while scaling the buffer.
fn apply_gain(buf: &mut [f32], gain: &mut f32, target: f32) {
    let step = 1.0 / FADE_FRAMES;
    for frame in buf.chunks_exact_mut(CHANNELS as usize) {
        if *gain < target {
            *gain = (*gain + step).min(target);
        } else if *gain > target {
            *gain = (*gain - step).max(target);
        }
        for sample in frame {
            *sample *= *gain;
        }
    }
}

fn run_audio_loop(
    pool: &PoolConfig,
    device: Option<&str>,
    period_frames: u32,
    buffer_periods: u32,
    control_rx: mpsc::Receiver<AudioCommand>,
    programs: Programs,
    selkie_programs: selkie::Programs,
) -> Result<(), String> {
    let rate = SAMPLE_RATE;
    let effects_memory = vec![0.0f32; rate as usize * 4].into_boxed_slice();
    let mut engine = Engine::new_with_effects_memory(rate as f32, effects_memory)
        .map_err(|err| format!("engine init: {err:?}"))?;
    // The instrument that plays renders on it.
    let mut pool = WorkerPool::new(pool).map_err(|err| format!("audio threads: {err}"))?;
    audio_threads::report(&pool);
    let mut oversampled = None;

    let samples_per_period = period_frames as usize * CHANNELS as usize;
    let mut float_buf = vec![0.0f32; samples_per_period];
    let mut writer = PeriodWriter::new(samples_per_period);
    let pace = Duration::from_micros(period_frames as u64 * 1_000_000 / rate as u64);

    let mut sink: Option<Sink> = None;
    let mut gain = 0.0f32;
    let mut next_open = Instant::now();
    // Whether the USB host has stopped taking the audio.
    let mut unread = false;
    let mut warned_for: Option<AudioOutput> = None;
    let mut feed = Feed::default();
    let mut meter = vec![(0.0f32, 0.0f32); period_frames as usize];
    let budget_ns = (period_frames as u64 * 1_000_000_000 / rate as u64) as u32;

    // Pick up where the player left off.
    engine.handle_control(GlobalParam::MasterVolume(UI.master_volume()));

    if let Some(restored) = programs.restore() {
        let Loaded {
            patch,
            patterns,
            copy,
        } = restored.contents.into();
        engine.apply_patch_with_patterns(*patch, patterns);
        programs.play(copy);
        feed.program_changed();
        match restored.program {
            Some((bank, program)) => {
                UI.set_program(bank, program);
                if restored.edited {
                    UI.mark_edited();
                }
            }
            None => UI.clear_program(),
        }
    }
    // Selkie is built and restored whether or not it plays, so that taking it
    // up reads and allocates nothing.
    let mut selkie = selkie::Synth::new(rate as f32, selkie_programs.clone())?;
    let (program, edited) = selkie.restore();
    let selkies = Playing { program, edited };
    selkie.take_up(UI.master_volume());
    // The status shows the program of the one that plays.
    let active = instrument::selected();
    let parked = match active {
        InstrumentKind::Hesper => selkies,
        InstrumentKind::Selkie => {
            let rev2s = Playing::of(&UI);
            match selkies.program {
                Some((bank, program)) => UI.set_program(bank, program),
                None => UI.clear_program(),
            }
            if selkies.edited {
                UI.mark_edited();
            }
            rev2s
        }
    };
    let mut rack = Rack::new(selkie, active, parked, rate);
    let mut tail_buf = vec![0.0f32; samples_per_period];
    // Whether the patch or its program changed since it was last kept, and when
    // that was: edits are kept a moment after the last one, not one by one.
    let mut unkept = false;
    let mut selkie_unkept = false;
    let mut kept_at = Instant::now();

    while RUNNING.load(Ordering::Relaxed) {
        let work_started = Instant::now();
        while let Ok(msg) = control_rx.try_recv() {
            // Only the instrument that plays is listened to.
            let msg = match msg {
                AudioCommand::Selkie(command) => {
                    if rack.active() == InstrumentKind::Selkie {
                        selkie_unkept |= rack.selkie.apply(command, &UI);
                    }
                    continue;
                }
                AudioCommand::SelkieDump(reply) => {
                    if rack.active() == InstrumentKind::Selkie {
                        rack.selkie.dump(reply);
                    }
                    continue;
                }
                msg if rack.active() != InstrumentKind::Hesper => {
                    discard_command(msg, &programs);
                    continue;
                }
                msg => msg,
            };
            let channel = match msg {
                AudioCommand::OnChannel(channel, _) => Some(channel),
                _ => None,
            };
            match msg {
                AudioCommand::Control(control) | AudioCommand::OnChannel(_, control) => {
                    feed.observe(control);
                    unkept |= UI.observe(control);
                    if let ControlMessage::EditPattern { target, edit } = control
                        && let Some(layer) = LayerId::from_target(target, engine.edit_layer())
                    {
                        programs.edit(layer, edit);
                    }
                    // Stack, Split and Multi Mode keep the music on either layer:
                    // as on the desktop, the transport reaches both.
                    if let ControlMessage::RunSequencer {
                        target: LayerTarget::Edit,
                        command,
                    } = control
                        && (engine.patch().mode != LayerMode::Normal
                            || engine.multi_mode().is_some())
                    {
                        for layer in [LayerId::A, LayerId::B] {
                            engine.handle_control(ControlMessage::RunSequencer {
                                target: LayerTarget::Explicit(layer.into()),
                                command,
                            });
                        }
                    } else if let Some(channel) = channel {
                        engine.handle_channel_control(channel, control);
                    } else {
                        engine.handle_control(control);
                    }
                }
                AudioCommand::Patch(contents) => {
                    change_program(&mut engine, &programs, contents);
                    feed.program_changed();
                    // It came from MIDI, not from a stored program.
                    UI.clear_program();
                    unkept = true;
                }
                AudioCommand::Program {
                    bank,
                    program,
                    contents,
                } => {
                    change_program(&mut engine, &programs, contents);
                    feed.program_changed();
                    UI.set_program(bank, program);
                    unkept = true;
                }
                AudioCommand::LayerProgram { layer, contents } => {
                    load_layer(&mut engine, &programs, layer, contents);
                    feed.program_changed();
                    unkept = true;
                }
                AudioCommand::Save { bank, program } => {
                    // What plays now becomes that program, as stored.
                    if programs.save_playing(bank, program, engine.patch().clone()) {
                        UI.set_program(bank, program);
                        unkept = true;
                    }
                }
                AudioCommand::Dump(reply) => programs.dump(engine.patch().clone(), reply),
                AudioCommand::Selkie(_) | AudioCommand::SelkieDump(_) => {}
            }
        }
        // The output is silent by now if another instrument was chosen.
        let selected = instrument::selected();
        if selected != rack.active() && gain == 0.0 {
            rack.switch(selected, &mut engine, &mut feed, &UI);
        }
        // Does nothing while it stays the same.
        engine.set_multi_mode(midi_settings::multi_mode());
        let wanted = oversampling::selected();
        if oversampled != Some(wanted) {
            engine.handle_control(GlobalParam::FilterOversampling(wanted));
            eprintln!("noctum: filter oversampling {}", oversampling::name(wanted));
            oversampled = Some(wanted);
        }
        if (unkept || selkie_unkept) && kept_at.elapsed() >= KEEP_AFTER {
            if unkept {
                let playing = rack.playing(InstrumentKind::Hesper, &UI);
                programs.remember(engine.patch().clone(), playing.program, playing.edited);
            }
            if selkie_unkept {
                let playing = rack.playing(InstrumentKind::Selkie, &UI);
                selkie_programs.remember(rack.selkie.contents(), playing.program, playing.edited);
            }
            (unkept, selkie_unkept) = (false, false);
            kept_at = Instant::now();
        }
        match rack.active() {
            InstrumentKind::Hesper => {
                engine.process_interleaved_with_jobs(&mut float_buf, CHANNELS as usize, &mut pool);
                report_to_panel(&engine, &mut feed, &float_buf, &mut meter);
            }
            InstrumentKind::Selkie => {
                rack.selkie
                    .render(&mut float_buf, CHANNELS as usize, &mut pool);
                rack.selkie.report(&SELKIE_MIRROR, &UI);
                meter_output(&float_buf, &mut meter);
                rack.render_tail(&mut engine, &mut tail_buf, CHANNELS as usize, &mut pool);
            }
        }
        discard_used(&mut engine, &programs);
        // After the screen was told all about it.
        instrument::set_active(rack.active());
        UI.add_load(
            work_started.elapsed().as_nanos().min(u32::MAX.into()) as u32,
            budget_ns,
        );

        let desired = audio_output();
        let switching = sink.as_ref().is_some_and(|s| s.kind != desired);
        UI.set_audio_streaming(sink.is_some() && !switching);
        // Fade to silence before an output goes away, and in when one opens.
        let leaving = instrument::selected() != rack.active();
        let target = if sink.is_some() && !switching && !leaving {
            1.0
        } else {
            0.0
        };
        apply_gain(&mut float_buf, &mut gain, target);

        let Some(active) = sink.as_ref() else {
            // No output yet: keep the engine running at real time and retry.
            if Instant::now() >= next_open {
                next_open = Instant::now() + OUTPUT_RETRY;
                match open_sink(desired, device, period_frames, buffer_periods) {
                    Ok(opened) => {
                        eprintln!(
                            "noctum: output {desired:?} opened, format={}",
                            opened.format
                        );
                        let _ = io::stderr().flush();
                        warned_for = None;
                        sink = Some(opened);
                        gain = 0.0;
                        continue;
                    }
                    Err(err) => {
                        // Log once per output, not on every retry.
                        if warned_for != Some(desired) {
                            warned_for = Some(desired);
                            eprintln!("noctum: output {desired:?} unavailable (retrying): {err}");
                            let _ = io::stderr().flush();
                        }
                    }
                }
            }
            thread::sleep(pace);
            continue;
        };

        let usb = active.kind == AudioOutput::Usb;
        let mut failed = false;
        // A write would block for seconds while the USB host records nothing,
        // and no command would be taken: the period is left out instead. Once
        // it has been, waiting one period keeps the engine in real time.
        unread = usb && !has_room(&active.pcm, if unread { pace } else { pace * 4 });
        let written = if unread {
            Ok(0)
        } else {
            writer.write(&active.pcm, active.format, &float_buf)
        };
        match written {
            Ok(_) => {}
            Err(msg) => match errno_of(&msg) {
                Some(libc::EPIPE) => {
                    host::count_overrun();
                    host::report("audio underrun".into());
                    active
                        .pcm
                        .prepare()
                        .map_err(|e| format!("pcm prepare: {e}"))?;
                }
                Some(libc::ESTRPIPE) => {
                    while active.pcm.state() == State::Suspended {
                        thread::sleep(Duration::from_millis(1));
                        let _ = active.pcm.resume();
                    }
                    active
                        .pcm
                        .prepare()
                        .map_err(|e| format!("pcm prepare: {e}"))?;
                }
                Some(libc::EIO) if usb => {
                    // ALSA can time out while the USB host isn't reading the input.
                    // The PCM is still running and can resume as soon as the host reads.
                    thread::sleep(Duration::from_millis(100));
                }
                _ => {
                    eprintln!("noctum: pcm write failed, closing output: {msg}");
                    failed = true;
                }
            },
        }

        if failed || (switching && gain == 0.0) {
            if let Some(old) = sink.take() {
                let _ = old.pcm.drop();
            }
            gain = 0.0;
            next_open = Instant::now();
        }
    }

    if let Some(active) = sink {
        let _ = active.pcm.drain();
    }
    Ok(())
}

fn change_program(engine: &mut Engine, programs: &Programs, contents: Loaded) {
    let Loaded {
        patch,
        patterns,
        copy,
    } = contents;
    engine.change_program_with_patterns((*patch).clone(), patterns);
    programs.play(copy);
    programs.discard(patch);
    discard_used(engine, programs);
}

/// What plays is then a mix of two programs: the one shown counts as edited.
fn load_layer(engine: &mut Engine, programs: &Programs, layer: LayerId, contents: Loaded) {
    let Loaded {
        patch,
        patterns,
        copy,
    } = contents;
    engine.change_layer_program(layer, &patch.layer_a, patterns);
    programs.play_layer(layer, copy);
    programs.discard(patch);
    discard_used(engine, programs);
    UI.mark_edited();
}

/// Frees, elsewhere, what a command holds for an instrument that is not playing.
fn discard_command(command: AudioCommand, programs: &Programs) {
    match command {
        AudioCommand::Patch(contents)
        | AudioCommand::Program { contents, .. }
        | AudioCommand::LayerProgram { contents, .. } => {
            let Loaded {
                patch,
                patterns,
                copy,
            } = contents;
            programs.discard(patch);
            programs.discard(patterns);
            programs.discard(copy);
        }
        _ => {}
    }
}

fn discard_used(engine: &mut Engine, programs: &Programs) {
    while let Some(patterns) = engine.take_used_patterns() {
        programs.discard(patterns);
    }
}

/// Tells the front panel what the engine just did: voices, level, the
/// pattern's place and the edit layer's program.
fn report_to_panel(engine: &Engine, feed: &mut Feed, output: &[f32], meter: &mut [(f32, f32)]) {
    UI.set_voices(engine.active_voice_count());
    UI.set_voice_mask(engine.active_voice_mask());
    meter_output(output, meter);

    let edit = engine.edit_layer();
    let patterns = engine.patterns().map(|patterns| patterns.layer(edit));
    UI.set_playback(Playback::new(
        engine.sequencer_running(edit),
        patterns,
        engine.pattern_position(edit),
    ));
    let patch = engine.patch();
    feed.publish(
        &MIRROR,
        patch.layer(edit),
        patterns,
        patch.mode,
        patch.split_point,
        edit,
    );
}

/// Shows the output's level in the status bar.
fn meter_output(output: &[f32], meter: &mut [(f32, f32)]) {
    for (frame, pair) in output.chunks_exact(CHANNELS as usize).zip(meter.iter_mut()) {
        *pair = (frame[0], frame[1]);
    }
    UI.add_output(meter);
}

/// Sound cards other than the USB gadget, as `hw` / `plughw` device names.
fn onboard_devices() -> Vec<String> {
    let Ok(cards) = std::fs::read_to_string("/proc/asound/cards") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in cards.lines() {
        // " 0 [audiocodec    ]: sun50iw9-codec - audiocodec"
        let Some((index, rest)) = line.trim_start().split_once(' ') else {
            continue;
        };
        if index.parse::<u32>().is_err() {
            continue;
        }
        let Some(id) = rest
            .trim_start()
            .strip_prefix('[')
            .and_then(|r| r.split(']').next())
        else {
            continue;
        };
        let id = id.trim();
        if id.eq_ignore_ascii_case("UAC2Gadget") || id.eq_ignore_ascii_case("Loopback") {
            continue;
        }
        out.push(format!("hw:{id},0"));
        out.push(format!("plughw:{id},0"));
    }
    out
}

/// Opens an output. `device` (`NOCTUM_AUDIO_DEVICE`) overrides the onboard cards.
fn open_sink(
    kind: AudioOutput,
    device: Option<&str>,
    period_frames: u32,
    buffer_periods: u32,
) -> Result<Sink, String> {
    let mut candidates: Vec<String> = Vec::new();
    match kind {
        AudioOutput::Onboard => {
            if let Some(device) = device {
                candidates.push(device.to_string());
            } else {
                candidates.extend(onboard_devices());
            }
        }
        AudioOutput::Usb => candidates.extend(GADGET_DEVICES.iter().map(|d| d.to_string())),
    }

    let mut last_err = String::from("no PCM candidates");
    let mut tried = std::collections::BTreeSet::new();
    for name in candidates {
        if !tried.insert(name.clone()) {
            continue;
        }
        match try_open_pcm(&name, period_frames, buffer_periods) {
            Ok((pcm, format)) => {
                eprintln!("noctum: opened PCM `{name}`");
                return Ok(Sink { pcm, format, kind });
            }
            Err(err) => last_err = format!("`{name}`: {err}"),
        }
    }
    Err(last_err)
}

fn try_open_pcm(
    device: &str,
    period_frames: u32,
    buffer_periods: u32,
) -> Result<(PCM, Format), String> {
    // UAC2 gadget is configured with p_ssize=3 (S24_3LE). Prefer that, then
    // fall back for plughw / other cards.
    let formats = [Format::s24_3(), Format::s32(), Format::s16()];
    let mut last_err = String::from("no formats");

    for format in formats {
        match try_open_pcm_format(device, period_frames, buffer_periods, format) {
            Ok(pcm) => return Ok((pcm, format)),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

fn try_open_pcm_format(
    device: &str,
    period_frames: u32,
    buffer_periods: u32,
    format: Format,
) -> Result<PCM, String> {
    let pcm = PCM::new(device, Direction::Playback, false)
        .map_err(|err| format!("open PCM `{device}`: {err}"))?;

    {
        let hwp = HwParams::any(&pcm).map_err(|err| format!("hw params: {err}"))?;
        hwp.set_channels(CHANNELS)
            .map_err(|err| format!("set channels: {err}"))?;
        hwp.set_rate(SAMPLE_RATE, ValueOr::Nearest)
            .map_err(|err| format!("set rate: {err}"))?;
        hwp.set_format(format)
            .map_err(|err| format!("set format {format}: {err}"))?;
        hwp.set_access(Access::RWInterleaved)
            .map_err(|err| format!("set access: {err}"))?;
        hwp.set_period_size_near(period_frames as alsa::pcm::Frames, ValueOr::Nearest)
            .map_err(|err| format!("set period: {err}"))?;
        hwp.set_buffer_size_near((period_frames * buffer_periods) as alsa::pcm::Frames)
            .map_err(|err| format!("set buffer: {err}"))?;
        pcm.hw_params(&hwp)
            .map_err(|err| format!("apply hw params ({format}): {err}"))?;
    }
    Ok(pcm)
}

fn install_signal_handlers(can_switch_output: bool) {
    unsafe extern "C" fn handler(_: libc::c_int) {
        RUNNING.store(false, Ordering::Relaxed);
    }
    unsafe extern "C" fn toggle_handler(_: libc::c_int) {
        set_audio_output(audio_output().toggled());
    }
    unsafe extern "C" fn usb_handler(_: libc::c_int) {
        set_audio_output(AudioOutput::Usb);
    }
    unsafe extern "C" fn onboard_handler(_: libc::c_int) {
        set_audio_output(AudioOutput::Onboard);
    }
    unsafe {
        libc::signal(libc::SIGINT, handler as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handler as *const () as libc::sighandler_t);
        for (signal, handler) in [
            (libc::SIGUSR1, toggle_handler as *const ()),
            (libc::SIGUSR2, usb_handler as *const ()),
            (libc::SIGHUP, onboard_handler as *const ()),
        ] {
            libc::signal(
                signal,
                if can_switch_output {
                    handler as libc::sighandler_t
                } else {
                    libc::SIG_IGN
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::jobs::SerialJobs;
    use noctum_core::sequencer::BankEdit;

    use super::*;

    #[test]
    fn fade_out_is_monotonic_and_reaches_silence() {
        let mut buf = vec![1.0f32; FADE_FRAMES as usize * 2 * CHANNELS as usize];
        let mut gain = 1.0;
        apply_gain(&mut buf, &mut gain, 0.0);
        let left: Vec<f32> = buf.iter().step_by(CHANNELS as usize).copied().collect();
        assert!(left.windows(2).all(|w| w[1] <= w[0]));
        assert!(left[0] > 0.99 && gain == 0.0 && *left.last().unwrap() == 0.0);
        // No step bigger than one fade increment: no click.
        assert!(
            left.windows(2)
                .all(|w| w[0] - w[1] <= 1.0 / FADE_FRAMES + 1e-6)
        );
    }

    #[test]
    fn the_panel_hears_what_the_engine_did() {
        // The engine is too big for a test thread's stack.
        thread::Builder::new()
            .stack_size(ENGINE_STACK_BYTES)
            .spawn(|| {
                let mut engine = Engine::new_with_effects_memory(
                    SAMPLE_RATE as f32,
                    vec![0.0f32; SAMPLE_RATE as usize * 4].into_boxed_slice(),
                )
                .unwrap();
                let mut feed = Feed::default();
                let mut output = vec![0.0f32; 128 * CHANNELS as usize];
                let mut meter = vec![(0.0, 0.0); 128];

                engine.process_interleaved(&mut output, CHANNELS as usize);
                report_to_panel(&engine, &mut feed, &output, &mut meter);

                let mut layer_seen = false;
                assert!(
                    MIRROR.read(|_| layer_seen = true),
                    "no program was published"
                );
                assert!(layer_seen);
                assert!(!UI.playback().running);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn a_layer_load_is_saved_and_restored_as_the_mix_that_plays() {
        thread::Builder::new()
            .stack_size(ENGINE_STACK_BYTES)
            .spawn(|| {
                let dir = env::temp_dir().join(format!("noctum-layer-{}", process::id()));
                let programs = Programs::open(dir.clone());
                let mut engine = Engine::new_with_effects_memory(
                    SAMPLE_RATE as f32,
                    vec![0.0f32; SAMPLE_RATE as usize * 4].into_boxed_slice(),
                )
                .unwrap();
                let program = |name: &str, pattern: usize| {
                    let mut patch = Patch::default();
                    for layer in [&mut patch.layer_a, &mut patch.layer_b] {
                        layer.name.clear();
                        layer.name.push_str(name).unwrap();
                    }
                    let mut program = Program::from(patch);
                    for bank in [LayerId::A, LayerId::B] {
                        for _ in 0..pattern {
                            let edit = BankEdit::Insert { pattern: 1 };
                            assert!(program.patterns.layer_mut(bank).apply(edit));
                        }
                    }
                    program
                };
                let playing = program("Old", 1);
                let other = program("New", 2);
                change_program(&mut engine, &programs, playing.clone().into());
                UI.set_program(0, 0);
                let mut output = vec![0.0f32; 128 * CHANNELS as usize];
                engine.process_interleaved(&mut output, CHANNELS as usize);

                load_layer(
                    &mut engine,
                    &programs,
                    LayerId::B,
                    Loaded::for_layer(other.clone()),
                );
                assert_eq!(UI.program().program, Some((0, 0)));
                assert!(UI.program().edited);

                let mut mix = playing;
                mix.patch.layer_b = other.patch.layer_a.clone();
                mix.patterns.layer_b = other.patterns.layer_a.clone();
                assert_eq!(engine.patterns().unwrap(), &mix.patterns);

                assert!(programs.save_playing(1, 2, engine.patch().clone()));
                programs.remember(engine.patch().clone(), Some((0, 0)), true);
                let until = Instant::now() + Duration::from_secs(5);
                let restored = loop {
                    if let Some(restored) = programs.restore().filter(|r| r.edited) {
                        break restored;
                    }
                    assert!(Instant::now() < until, "nothing was kept");
                    thread::sleep(Duration::from_millis(5));
                };
                let saved = programs.load(1, 2).unwrap();
                for kept in [saved, restored.contents] {
                    assert_eq!(kept.patterns, mix.patterns);
                    assert_eq!(kept.layer_a.name.as_str(), "Old");
                    assert_eq!(kept.layer_b.name.as_str(), "New");
                }
                std::fs::remove_dir_all(dir).unwrap();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn a_change_of_instrument_holds_nothing_and_keeps_each_program() {
        thread::Builder::new()
            .stack_size(ENGINE_STACK_BYTES)
            .spawn(|| {
                let dir = env::temp_dir().join(format!("noctum-rack-{}", process::id()));
                let mut engine = Engine::new_with_effects_memory(
                    SAMPLE_RATE as f32,
                    vec![0.0f32; SAMPLE_RATE as usize * 4].into_boxed_slice(),
                )
                .unwrap();
                let mut synth =
                    selkie::Synth::new(SAMPLE_RATE as f32, selkie::Programs::open(dir.clone()))
                        .unwrap();
                synth.restore();
                let status = UiStatus::new();
                status.set_program(2, 5);
                status.mark_edited();
                let selkies = Playing {
                    program: Some((0, 0)),
                    edited: false,
                };
                let mut rack = Rack::new(synth, InstrumentKind::Hesper, selkies, SAMPLE_RATE);
                let mut feed = Feed::default();
                let mut patch = Patch::default();
                patch.layer_a.name.clear();
                patch.layer_a.name.push_str("Mine").unwrap();
                engine.apply_patch_with_patterns(patch, Default::default());
                let mut output = vec![0.0f32; 512 * CHANNELS as usize];
                for message in [
                    ControlMessage::SustainPedal { pressed: true },
                    ControlMessage::NoteOn {
                        note: 48,
                        velocity: 1.0,
                    },
                ] {
                    engine.handle_control(message);
                }
                engine.process_interleaved(&mut output, CHANNELS as usize);
                assert!(engine.active_voice_count() > 0);
                let written = |engine: &Engine| {
                    let program = Program::from(engine.patch().clone());
                    serde_json::to_string(&noctum_hesper::instrument::preset::json::to_file(
                        &program,
                    ))
                    .unwrap()
                };
                let patch = written(&engine);

                rack.switch(InstrumentKind::Selkie, &mut engine, &mut feed, &status);
                assert_eq!(rack.active(), InstrumentKind::Selkie);
                assert_eq!(Playing::of(&status), selkies);
                // What is left of Hesper dies away unheard and then rests.
                let mut periods = 0;
                while rack.has_tail() {
                    rack.render_tail(&mut engine, &mut output, CHANNELS as usize, &mut SerialJobs);
                    periods += 1;
                    assert!(periods < 4000, "it never fell silent");
                }
                assert_eq!(engine.active_voice_count(), 0);
                rack.selkie.apply(
                    selkie::Command::Control(ControlMessage::NoteOn {
                        note: 40,
                        velocity: 1.0,
                    }),
                    &status,
                );
                rack.selkie
                    .render(&mut output, CHANNELS as usize, &mut SerialJobs);

                rack.switch(InstrumentKind::Hesper, &mut engine, &mut feed, &status);
                assert_eq!(rack.selkie.engine().held_note(), None);
                assert!(!rack.selkie.engine().is_sounding());
                assert_eq!(
                    Playing::of(&status),
                    Playing {
                        program: Some((2, 5)),
                        edited: true
                    }
                );
                assert_eq!(rack.playing(InstrumentKind::Selkie, &status), selkies);
                assert_eq!(written(&engine), patch);
                engine.process_interleaved(&mut output, CHANNELS as usize);
                assert_eq!(engine.active_voice_count(), 0);
                let _ = std::fs::remove_dir_all(dir);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn fade_in_starts_silent() {
        let mut buf = vec![1.0f32; 64 * CHANNELS as usize];
        let mut gain = 0.0;
        apply_gain(&mut buf, &mut gain, 1.0);
        assert!(buf[0] < 0.01 && buf.windows(2).all(|w| w[1] >= w[0]));
    }
}
