//! The instruments of the app, as the shell uses them.
//!
//! Each instrument is a crate with a struct whose methods have these names, and
//! a variant here. Every method is one `match`, so the compiler lists what a new
//! instrument has to answer. All of them run on the UI thread, and only for the
//! instrument that is selected. The others keep their patch, with unsaved edits and
//! history, for when it is their turn ([`Instruments`]).
//!
//! The order of a frame: [`Instrument::take_keys`], [`Instrument::tick`],
//! [`Instrument::mcp`], [`Instrument::finish_tick`], [`Instrument::undo`] or
//! [`Instrument::redo`], [`Instrument::apply_keys`], what the user did in the top
//! bar, then the page of the tab. The engine is not here: see [`crate::engine`].

use std::{
    ops::{Deref, DerefMut},
    path::Path,
};

use eframe::egui;

use noctum_desktop_core::{
    computer_keyboard::KeyboardNote,
    config::MidiSettings,
    device::DeviceInstrument,
    host::{EngineStatus, HostState, InstrumentInfo, NewSession},
    mcp::op::McpOp,
    midi::InputChanges,
    settings::MidiState,
};
use noctum_desktop_hesper::{self as hesper, Hesper};
use noctum_desktop_selkie::Selkie;
use noctum_desktop_talos::Talos;
use noctum_protocol::format;

use crate::{
    engine::RenderOptions,
    mcp::{Guide, Reply, Snapshot},
};

/// Which instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstrumentKind {
    Hesper,
    Selkie,
    Talos,
}

impl InstrumentKind {
    /// In the order of the selector. The first is the one of a new install.
    pub const ALL: [Self; 3] = [Self::Hesper, Self::Selkie, Self::Talos];

    pub fn info(self) -> &'static InstrumentInfo {
        match self {
            Self::Hesper => &Hesper::INFO,
            Self::Selkie => &Selkie::INFO,
            Self::Talos => &Talos::INFO,
        }
    }

    /// What it tells MCP clients without its live patch, on their threads.
    pub fn guide(self) -> Guide {
        match self {
            Self::Hesper => Guide::Hesper,
            Self::Selkie => Guide::Selkie,
            Self::Talos => Guide::Talos,
        }
    }

    /// Those that can be selected instead of this one.
    pub fn others(self) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |kind| *kind != self)
    }

    /// The one that the settings call `folder`, if this build has it.
    pub fn with_folder(folder: &str) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|kind| kind.info().folder == folder)
    }
}

/// Every instrument, and which one is selected. It stands for that one.
pub struct Instruments {
    all: [Instrument; 3],
    selected: InstrumentKind,
    /// Those that were selected in this run. The files of the others are left alone.
    used: Vec<InstrumentKind>,
}

impl Instruments {
    pub fn new(hesper: Hesper, selkie: Selkie, talos: Talos, selected: InstrumentKind) -> Self {
        Self {
            all: [
                Instrument::Hesper(Box::new(hesper)),
                Instrument::Selkie(Box::new(selkie)),
                Instrument::Talos(Box::new(talos)),
            ],
            selected,
            used: vec![selected],
        }
    }

    pub fn selected(&self) -> InstrumentKind {
        self.selected
    }

    /// The folder with the files of `kind`, which need not be selected.
    pub fn folder_of(&self, kind: InstrumentKind) -> &Path {
        self.all[self.index_of(kind)].folder()
    }

    /// Makes `kind` the one that this stands for. What goes with that is for the app.
    pub fn select(&mut self, kind: InstrumentKind) {
        self.selected = kind;
        if !self.used.contains(&kind) {
            self.used.push(kind);
        }
    }

    /// The app closes: each one that was used ends and saves.
    pub fn close(&mut self) {
        for instrument in &mut self.all {
            if self.used.contains(&instrument.kind()) {
                instrument.close();
                instrument.save();
            }
        }
    }

    fn index(&self) -> usize {
        self.index_of(self.selected)
    }

    fn index_of(&self, kind: InstrumentKind) -> usize {
        let place = |instrument: &Instrument| instrument.kind() == kind;
        self.all
            .iter()
            .position(place)
            .expect("there is one of each kind")
    }
}

impl Deref for Instruments {
    type Target = Instrument;

    fn deref(&self) -> &Instrument {
        &self.all[self.index()]
    }
}

impl DerefMut for Instruments {
    fn deref_mut(&mut self) -> &mut Instrument {
        let index = self.index();
        &mut self.all[index]
    }
}

pub enum Instrument {
    Hesper(Box<Hesper>),
    Selkie(Box<Selkie>),
    Talos(Box<Talos>),
}

impl Instrument {
    pub fn kind(&self) -> InstrumentKind {
        match self {
            Self::Hesper(_) => InstrumentKind::Hesper,
            Self::Selkie(_) => InstrumentKind::Selkie,
            Self::Talos(_) => InstrumentKind::Talos,
        }
    }

    /// Its name and which optional parts it has. The shell leaves out what it
    /// lacks.
    pub fn info(&self) -> &'static InstrumentInfo {
        self.kind().info()
    }

    /// The engine to start the audio with: which one, and what of its settings
    /// needs a new session. The shell adds devices and sample rate.
    pub fn render_options(&self) -> RenderOptions {
        match self {
            Self::Hesper(hesper) => RenderOptions::Hesper(hesper.engine_options()),
            Self::Selkie(_) => RenderOptions::Selkie,
            Self::Talos(_) => RenderOptions::Talos,
        }
    }

    /// The folder with its files.
    pub fn folder(&self) -> &Path {
        match self {
            Self::Hesper(hesper) => hesper.folder(),
            Self::Selkie(selkie) => selkie.folder(),
            Self::Talos(talos) => talos.folder(),
        }
    }

    /// What a Noctum device calls it, if devices play it.
    pub fn device(&self) -> Option<DeviceInstrument> {
        match self {
            Self::Hesper(_) => Some(DeviceInstrument {
                id: format::instrument::HESPER as u8,
                banks: 8,
            }),
            Self::Selkie(_) => Some(DeviceInstrument {
                id: format::instrument::SELKIE as u8,
                banks: 2,
            }),
            Self::Talos(_) => None,
        }
    }

    /// The live patch in the preset format.
    pub fn device_program(&self) -> Result<Vec<u8>, String> {
        match self {
            Self::Hesper(hesper) => hesper.device_program(),
            Self::Selkie(selkie) => selkie.device_program(),
            Self::Talos(_) => Err("Devices do not play Talos.".to_owned()),
        }
    }

    /// Makes what came from a device the live patch.
    pub fn load_device_program(&mut self, host: &HostState, bytes: &[u8]) -> Result<(), String> {
        match self {
            Self::Hesper(hesper) => hesper.load_device_program(host, bytes),
            Self::Selkie(selkie) => selkie.load_device_program(host, bytes),
            Self::Talos(_) => Err("Devices do not play Talos.".to_owned()),
        }
    }

    /// Takes a value that a device turned.
    pub fn apply_device_param(&mut self, layer: u8, position: u32, value: f32) {
        match self {
            Self::Hesper(hesper) => hesper.apply_device_param(layer, position, value),
            Self::Selkie(selkie) => selkie.apply_device_param(layer, position, value),
            Self::Talos(_) => {}
        }
    }

    /// When it is selected, at the start of the app too: connect the MIDI output of
    /// [`HostState::desktop`], and play the patch as it was left. The MIDI inputs are
    /// open, and [`Self::audio_started`] follows once there is a session.
    pub fn start(&mut self, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.start(host),
            Self::Selkie(selkie) => selkie.start(host),
            Self::Talos(talos) => talos.start(host),
        }
    }

    /// A new session plays, and its engine knows nothing yet: send it the live
    /// patch, the engine settings and the master volume, or silence while muted.
    /// The hardware on its MIDI output may need nothing.
    pub fn audio_started(&mut self, host: &HostState, session: NewSession) {
        match self {
            Self::Hesper(hesper) => hesper.audio_started(host, session),
            Self::Selkie(selkie) => selkie.audio_started(host),
            Self::Talos(talos) => talos.audio_started(host),
        }
    }

    /// A key of the computer keyboard went down or up: play it on the engine and
    /// on the instrument's MIDI output.
    pub fn note(&self, note: KeyboardNote) {
        match self {
            Self::Hesper(hesper) => hesper.note(note),
            Self::Selkie(selkie) => selkie.note(note),
            Self::Talos(talos) => talos.note(note),
        }
    }

    /// Stop All: end every note, whoever started it, on the engine and on the
    /// MIDI output, where pedals, wheels and the sequencer come to rest too.
    pub fn stop_all(&self) {
        match self {
            Self::Hesper(hesper) => hesper.stop_all(),
            Self::Selkie(selkie) => selkie.stop_all(),
            Self::Talos(talos) => talos.stop_all(),
        }
    }

    /// After every change of the MIDI inputs, which has been made already: end what
    /// they held and cannot end themselves any more.
    pub fn midi_inputs_changed(&self, changes: &InputChanges) {
        match self {
            Self::Hesper(hesper) => hesper.midi_inputs_changed(changes),
            Self::Selkie(selkie) => selkie.midi_inputs_changed(changes),
            Self::Talos(talos) => talos.midi_inputs_changed(changes),
        }
    }

    /// The user set [`HostState::master_volume`]: pass it to the engine and to
    /// the hardware. While muted, neither.
    pub fn master_volume_changed(&self, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.master_volume_changed(host),
            Self::Selkie(selkie) => selkie.master_volume_changed(host),
            Self::Talos(talos) => talos.master_volume_changed(host),
        }
    }

    /// The user chose what to hear: silence the engine or give it its volume
    /// back, by [`HostState::synth_muted`]. The hardware keeps its volume.
    pub fn mute_changed(&self, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.mute_changed(host),
            Self::Selkie(selkie) => selkie.mute_changed(host),
            Self::Talos(talos) => talos.mute_changed(host),
        }
    }

    /// The voices for the status bar, and whether a sequence plays, which makes
    /// the window draw at full rate.
    pub fn status(&self) -> EngineStatus {
        match self {
            Self::Hesper(hesper) => hesper.status(),
            Self::Selkie(selkie) => selkie.status(),
            Self::Talos(talos) => talos.status(),
        }
    }

    /// Before each frame of the main window: remove from `input` the keys that
    /// mean something on [`HostState::tab`], such as the arrows in the patch
    /// browser, and remember them. What is left plays notes. `typing` is whether
    /// a text field has the keyboard.
    pub fn take_keys(
        &mut self,
        ctx: &egui::Context,
        input: &mut egui::RawInput,
        typing: bool,
        host: &HostState,
    ) {
        match self {
            Self::Hesper(hesper) => hesper.take_keys(ctx, input, typing, host),
            Self::Selkie(selkie) => selkie.take_keys(ctx, input, typing, host),
            Self::Talos(talos) => talos.take_keys(ctx, input, typing, host),
        }
    }

    /// Once a frame, before drawing, also while the window is hidden: take what
    /// the engine and MIDI sent, and keep the history. A master volume from MIDI
    /// goes into `host`.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        match self {
            Self::Hesper(hesper) => hesper.tick(ctx, host),
            Self::Selkie(selkie) => selkie.tick(ctx, host),
            Self::Talos(talos) => talos.tick(ctx, host),
        }
    }

    /// Between [`Self::tick`] and [`Self::finish_tick`], for each call of an MCP
    /// tool that waits: check what the client wrote, do it to the live patch, the
    /// library or a buffer, and tell the history which tool it was. An error says
    /// what would have been right, or that the instrument has no such thing. A
    /// master volume goes into `host`.
    pub fn mcp(&mut self, host: &mut HostState, op: McpOp) -> Result<Reply, String> {
        match self {
            Self::Hesper(hesper) => Ok(hesper.mcp(host, op)?.map(Snapshot::Hesper)),
            Self::Selkie(selkie) => Ok(selkie.mcp(host, op)?.map(Snapshot::Selkie)),
            Self::Talos(talos) => Ok(talos.mcp(host, op)?.map(Snapshot::Talos)),
        }
    }

    /// Likewise, to make the sound of a comparison the live one. It has to be of
    /// this instrument.
    pub fn apply_attempt(
        &mut self,
        host: &mut HostState,
        attempt: Snapshot,
    ) -> Result<Reply, String> {
        match (self, attempt) {
            (Self::Hesper(hesper), Snapshot::Hesper(attempt)) => {
                Ok(hesper.apply_attempt(host, attempt)?.map(Snapshot::Hesper))
            }
            (Self::Selkie(selkie), Snapshot::Selkie(attempt)) => {
                Ok(selkie.apply_attempt(host, &attempt).map(Snapshot::Selkie))
            }
            (Self::Talos(talos), Snapshot::Talos(attempt)) => {
                Ok(talos.apply_attempt(host, &attempt).map(Snapshot::Talos))
            }
            // One of another instrument.
            (_, attempt) => {
                let name = attempt.kind().info().name;
                Err(format!("This attempt is a sound of {name}."))
            }
        }
    }

    /// The rest of the tick, after the MCP tools: do what waits, and send what the
    /// frame left for the MIDI output.
    pub fn finish_tick(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.finish_tick(ctx, host),
            Self::Selkie(selkie) => selkie.finish_tick(ctx, host),
            Self::Talos(talos) => talos.finish_tick(ctx, host),
        }
    }

    /// Go back one step in the patch history, and play what comes.
    pub fn undo(&mut self, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.undo(host),
            Self::Selkie(selkie) => selkie.undo(host),
            Self::Talos(talos) => talos.undo(host),
        }
    }

    /// Go forward again.
    pub fn redo(&mut self, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.redo(host),
            Self::Selkie(selkie) => selkie.redo(host),
            Self::Talos(talos) => talos.redo(host),
        }
    }

    /// Do what the keys of [`Self::take_keys`] ask for, before the page is drawn,
    /// so that this frame shows it. Those of the patch browser wait for its panel.
    pub fn apply_keys(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.apply_keys(ctx),
            Self::Selkie(selkie) => selkie.apply_keys(ctx, host),
            Self::Talos(talos) => talos.apply_keys(ctx, host),
        }
    }

    /// Draw the bars and modules of the sound.
    pub fn sound_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.sound_tab(ui, host),
            Self::Selkie(selkie) => selkie.sound_tab(ui, host),
            Self::Talos(talos) => talos.sound_tab(ui, host),
        }
    }

    /// Draw the sequencer. Called only with [`InstrumentInfo::sequencer`].
    pub fn sequencer_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.sequencer_tab(ui, host),
            Self::Selkie(selkie) => selkie.sequencer_tab(ui, host),
            Self::Talos(talos) => talos.sequencer_tab(ui, host),
        }
    }

    /// Draw the instrument's own settings, below those of the app and its name.
    /// Its lists are `list_height` high, side by side, so that the page fills the
    /// window.
    pub fn settings_tab(&mut self, ui: &mut egui::Ui, list_height: f32) {
        match self {
            Self::Hesper(hesper) => hesper.settings_tab(ui, list_height),
            Self::Selkie(selkie) => selkie.settings_tab(ui),
            Self::Talos(talos) => talos.settings_tab(ui),
        }
    }

    /// Whether a setting of its own needs a new audio session, which gets
    /// [`Self::render_options`] then.
    pub fn audio_pending(&self) -> bool {
        match self {
            Self::Hesper(hesper) => hesper.audio_pending(),
            Self::Selkie(_) => false,
            Self::Talos(_) => false,
        }
    }

    /// How its MIDI output and the clock are doing, asked while the Settings page is
    /// open.
    pub fn midi_state(&self) -> MidiState {
        match self {
            Self::Hesper(hesper) => hesper.midi_state(),
            Self::Selkie(selkie) => selkie.midi_state(),
            Self::Talos(talos) => talos.midi_state(),
        }
    }

    /// The user chose a MIDI output, or none: connect it. The same one again tries
    /// again.
    pub fn connect_midi_output(&self, host: &HostState) {
        match self {
            Self::Hesper(hesper) => hesper.connect_midi_output(host),
            Self::Selkie(selkie) => selkie.connect_midi_output(host),
            Self::Talos(talos) => talos.connect_midi_output(host),
        }
    }

    /// After each frame of the Settings page: follow the clock and the output's
    /// channel of [`HostState::desktop`], which were `previous` before. The inputs
    /// have followed already.
    pub fn follow_midi_settings(&self, host: &HostState, previous: &MidiSettings) {
        match self {
            Self::Hesper(hesper) => hesper.follow_midi_settings(host, previous),
            Self::Selkie(selkie) => selkie.follow_midi_settings(host, previous),
            Self::Talos(talos) => talos.follow_midi_settings(host, previous),
        }
    }

    /// What draws its [`InstrumentInfo::analysis_tabs`]. The analysis window is
    /// drawn outside the frame of the main window, where the instrument cannot be
    /// borrowed, so this is a handle on what they show.
    pub fn analysis_views(&self) -> AnalysisViews {
        match self {
            Self::Hesper(hesper) => AnalysisViews::Hesper(hesper.analysis_views()),
            Self::Selkie(_) => AnalysisViews::None,
            Self::Talos(_) => AnalysisViews::None,
        }
    }

    /// Another instrument is selected, and [`Self::save`] follows: end all that is held,
    /// on the MIDI output too, and close that. Nothing calls it then until
    /// [`Self::start`].
    pub fn leave(&mut self) {
        match self {
            Self::Hesper(hesper) => hesper.leave(),
            Self::Selkie(selkie) => selkie.leave(),
            Self::Talos(talos) => talos.leave(),
        }
    }

    /// Every half minute and at the end: write the live patch, the history and the
    /// instrument's settings, each only if it changed.
    pub fn save(&mut self) {
        match self {
            Self::Hesper(hesper) => hesper.save(),
            Self::Selkie(selkie) => selkie.save(),
            Self::Talos(talos) => talos.save(),
        }
    }

    /// The app closes, and saves after this: stop on the patch being browsed, end
    /// what is held on the MIDI output, and close it.
    pub fn close(&mut self) {
        match self {
            Self::Hesper(hesper) => hesper.close(),
            Self::Selkie(selkie) => selkie.close(),
            Self::Talos(talos) => talos.close(),
        }
    }
}

/// The analysis views of an instrument, apart from it.
pub enum AnalysisViews {
    Hesper(hesper::AnalysisViews),
    /// It has none of its own.
    None,
}

impl AnalysisViews {
    /// Draws the tab with index `tab` of [`InstrumentInfo::analysis_tabs`].
    pub fn show(&self, ui: &mut egui::Ui, tab: usize) {
        match self {
            Self::Hesper(views) => views.show(ui, tab),
            Self::None => {}
        }
    }
}
