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

use synth_desktop_chimera::Chimera;
use synth_desktop_core::{
    computer_keyboard::KeyboardNote,
    config::MidiSettings,
    host::{EngineStatus, HostState, InstrumentInfo, NewSession},
    mcp::op::McpOp,
    midi::InputChanges,
    settings::MidiState,
};
use synth_desktop_prophet_rev2::{self as rev2, Rev2};

use crate::{
    engine::RenderOptions,
    mcp::{Guide, Reply, Snapshot},
};

/// Which instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstrumentKind {
    Rev2,
    Chimera,
}

impl InstrumentKind {
    /// In the order of the selector. The first is the one of a new install.
    pub const ALL: [Self; 2] = [Self::Rev2, Self::Chimera];

    pub fn info(self) -> &'static InstrumentInfo {
        match self {
            Self::Rev2 => &Rev2::INFO,
            Self::Chimera => &Chimera::INFO,
        }
    }

    /// What it tells MCP clients without its live patch, on their threads.
    pub fn guide(self) -> Guide {
        match self {
            Self::Rev2 => Guide::Rev2,
            Self::Chimera => Guide::Chimera,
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
    all: [Instrument; 2],
    selected: InstrumentKind,
    /// Those that were selected in this run. The files of the others are left alone.
    used: Vec<InstrumentKind>,
}

impl Instruments {
    pub fn new(rev2: Rev2, chimera: Chimera, selected: InstrumentKind) -> Self {
        Self {
            all: [
                Instrument::Rev2(Box::new(rev2)),
                Instrument::Chimera(Box::new(chimera)),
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
    Rev2(Box<Rev2>),
    Chimera(Box<Chimera>),
}

impl Instrument {
    pub fn kind(&self) -> InstrumentKind {
        match self {
            Self::Rev2(_) => InstrumentKind::Rev2,
            Self::Chimera(_) => InstrumentKind::Chimera,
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
            Self::Rev2(rev2) => RenderOptions::Rev2(rev2.engine_options()),
            Self::Chimera(_) => RenderOptions::Chimera,
        }
    }

    /// The folder with its files.
    pub fn folder(&self) -> &Path {
        match self {
            Self::Rev2(rev2) => rev2.folder(),
            Self::Chimera(chimera) => chimera.folder(),
        }
    }

    /// When it is selected, at the start of the app too: connect the MIDI output of
    /// [`HostState::desktop`], and play the patch as it was left. The MIDI inputs are
    /// open, and [`Self::audio_started`] follows once there is a session.
    pub fn start(&mut self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.start(host),
            Self::Chimera(chimera) => chimera.start(host),
        }
    }

    /// A new session plays, and its engine knows nothing yet: send it the live
    /// patch, the engine settings and the master volume, or silence while muted.
    /// The hardware on its MIDI output may need nothing.
    pub fn audio_started(&mut self, host: &HostState, session: NewSession) {
        match self {
            Self::Rev2(rev2) => rev2.audio_started(host, session),
            Self::Chimera(chimera) => chimera.audio_started(host),
        }
    }

    /// A key of the computer keyboard went down or up: play it on the engine and
    /// on the instrument's MIDI output.
    pub fn note(&self, note: KeyboardNote) {
        match self {
            Self::Rev2(rev2) => rev2.note(note),
            Self::Chimera(chimera) => chimera.note(note),
        }
    }

    /// Stop All: end every note, whoever started it, on the engine and on the
    /// MIDI output, where pedals, wheels and the sequencer come to rest too.
    pub fn stop_all(&self) {
        match self {
            Self::Rev2(rev2) => rev2.stop_all(),
            Self::Chimera(chimera) => chimera.stop_all(),
        }
    }

    /// After every change of the MIDI inputs, which has been made already: end what
    /// they held and cannot end themselves any more.
    pub fn midi_inputs_changed(&self, changes: &InputChanges) {
        match self {
            Self::Rev2(rev2) => rev2.midi_inputs_changed(changes),
            Self::Chimera(chimera) => chimera.midi_inputs_changed(changes),
        }
    }

    /// The user set [`HostState::master_volume`]: pass it to the engine and to
    /// the hardware. While muted, neither.
    pub fn master_volume_changed(&self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.master_volume_changed(host),
            Self::Chimera(chimera) => chimera.master_volume_changed(host),
        }
    }

    /// The user chose what to hear: silence the engine or give it its volume
    /// back, by [`HostState::synth_muted`]. The hardware keeps its volume.
    pub fn mute_changed(&self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.mute_changed(host),
            Self::Chimera(chimera) => chimera.mute_changed(host),
        }
    }

    /// The voices for the status bar, and whether a sequence plays, which makes
    /// the window draw at full rate.
    pub fn status(&self) -> EngineStatus {
        match self {
            Self::Rev2(rev2) => rev2.status(),
            Self::Chimera(chimera) => chimera.status(),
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
            Self::Rev2(rev2) => rev2.take_keys(ctx, input, typing, host),
            Self::Chimera(chimera) => chimera.take_keys(ctx, input, typing, host),
        }
    }

    /// Once a frame, before drawing, also while the window is hidden: take what
    /// the engine and MIDI sent, and keep the history. A master volume from MIDI
    /// goes into `host`.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        match self {
            Self::Rev2(rev2) => rev2.tick(ctx, host),
            Self::Chimera(chimera) => chimera.tick(ctx, host),
        }
    }

    /// Between [`Self::tick`] and [`Self::finish_tick`], for each call of an MCP
    /// tool that waits: check what the client wrote, do it to the live patch, the
    /// library or a buffer, and tell the history which tool it was. An error says
    /// what would have been right, or that the instrument has no such thing. A
    /// master volume goes into `host`.
    pub fn mcp(&mut self, host: &mut HostState, op: McpOp) -> Result<Reply, String> {
        match self {
            Self::Rev2(rev2) => Ok(rev2.mcp(host, op)?.map(Snapshot::Rev2)),
            Self::Chimera(chimera) => Ok(chimera.mcp(host, op)?.map(Snapshot::Chimera)),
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
            (Self::Rev2(rev2), Snapshot::Rev2(attempt)) => {
                Ok(rev2.apply_attempt(host, attempt)?.map(Snapshot::Rev2))
            }
            (Self::Chimera(chimera), Snapshot::Chimera(attempt)) => {
                Ok(chimera.apply_attempt(host, &attempt).map(Snapshot::Chimera))
            }
            (Self::Rev2(_), attempt @ Snapshot::Chimera(_))
            | (Self::Chimera(_), attempt @ Snapshot::Rev2(_)) => {
                let name = attempt.kind().info().name;
                Err(format!("This attempt is a sound of {name}."))
            }
        }
    }

    /// The rest of the tick, after the MCP tools: do what waits, and send what the
    /// frame left for the MIDI output.
    pub fn finish_tick(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.finish_tick(ctx, host),
            Self::Chimera(chimera) => chimera.finish_tick(ctx, host),
        }
    }

    /// Go back one step in the patch history, and play what comes.
    pub fn undo(&mut self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.undo(host),
            Self::Chimera(chimera) => chimera.undo(host),
        }
    }

    /// Go forward again.
    pub fn redo(&mut self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.redo(host),
            Self::Chimera(chimera) => chimera.redo(host),
        }
    }

    /// Do what the keys of [`Self::take_keys`] ask for, before the page is drawn,
    /// so that this frame shows it. Those of the patch browser wait for its panel.
    pub fn apply_keys(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.apply_keys(ctx),
            Self::Chimera(chimera) => chimera.apply_keys(ctx, host),
        }
    }

    /// Draw the bars and modules of the sound.
    pub fn sound_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.sound_tab(ui, host),
            Self::Chimera(chimera) => chimera.sound_tab(ui, host),
        }
    }

    /// Draw the sequencer. Called only with [`InstrumentInfo::sequencer`].
    pub fn sequencer_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.sequencer_tab(ui, host),
            Self::Chimera(chimera) => chimera.sequencer_tab(ui, host),
        }
    }

    /// Draw the instrument's own settings, below those of the app and its name.
    /// Its lists are `list_height` high, side by side, so that the page fills the
    /// window.
    pub fn settings_tab(&mut self, ui: &mut egui::Ui, list_height: f32) {
        match self {
            Self::Rev2(rev2) => rev2.settings_tab(ui, list_height),
            Self::Chimera(chimera) => chimera.settings_tab(ui),
        }
    }

    /// Whether a setting of its own needs a new audio session, which gets
    /// [`Self::render_options`] then.
    pub fn audio_pending(&self) -> bool {
        match self {
            Self::Rev2(rev2) => rev2.audio_pending(),
            Self::Chimera(_) => false,
        }
    }

    /// How its MIDI output and the clock are doing, asked while the Settings page is
    /// open.
    pub fn midi_state(&self) -> MidiState {
        match self {
            Self::Rev2(rev2) => rev2.midi_state(),
            Self::Chimera(chimera) => chimera.midi_state(),
        }
    }

    /// The user chose a MIDI output, or none: connect it. The same one again tries
    /// again.
    pub fn connect_midi_output(&self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.connect_midi_output(host),
            Self::Chimera(chimera) => chimera.connect_midi_output(host),
        }
    }

    /// After each frame of the Settings page: follow the clock and the output's
    /// channel of [`HostState::desktop`], which were `previous` before. The inputs
    /// have followed already.
    pub fn follow_midi_settings(&self, host: &HostState, previous: &MidiSettings) {
        match self {
            Self::Rev2(rev2) => rev2.follow_midi_settings(host, previous),
            Self::Chimera(chimera) => chimera.follow_midi_settings(host, previous),
        }
    }

    /// What draws its [`InstrumentInfo::analysis_tabs`]. The analysis window is
    /// drawn outside the frame of the main window, where the instrument cannot be
    /// borrowed, so this is a handle on what they show.
    pub fn analysis_views(&self) -> AnalysisViews {
        match self {
            Self::Rev2(rev2) => AnalysisViews::Rev2(rev2.analysis_views()),
            Self::Chimera(_) => AnalysisViews::None,
        }
    }

    /// Another instrument is selected, and [`Self::save`] follows: end all that is held,
    /// on the MIDI output too, and close that. Nothing calls it then until
    /// [`Self::start`].
    pub fn leave(&mut self) {
        match self {
            Self::Rev2(rev2) => rev2.leave(),
            Self::Chimera(chimera) => chimera.leave(),
        }
    }

    /// Every half minute and at the end: write the live patch, the history and the
    /// instrument's settings, each only if it changed.
    pub fn save(&mut self) {
        match self {
            Self::Rev2(rev2) => rev2.save(),
            Self::Chimera(chimera) => chimera.save(),
        }
    }

    /// The app closes, and saves after this: stop on the patch being browsed, end
    /// what is held on the MIDI output, and close it.
    pub fn close(&mut self) {
        match self {
            Self::Rev2(rev2) => rev2.close(),
            Self::Chimera(chimera) => chimera.close(),
        }
    }
}

/// The analysis views of an instrument, apart from it.
pub enum AnalysisViews {
    Rev2(rev2::AnalysisViews),
    /// It has none of its own.
    None,
}

impl AnalysisViews {
    /// Draws the tab with index `tab` of [`InstrumentInfo::analysis_tabs`].
    pub fn show(&self, ui: &mut egui::Ui, tab: usize) {
        match self {
            Self::Rev2(views) => views.show(ui, tab),
            Self::None => {}
        }
    }
}
