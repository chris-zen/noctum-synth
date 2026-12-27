//! The instruments of the app, as the shell uses them.
//!
//! Each instrument is a crate with a struct whose methods have these names, and
//! a variant here. Every method is one `match`, so the compiler lists what a new
//! instrument has to answer. All of them run on the UI thread, and only for the
//! instrument that is selected.
//!
//! The order of a frame: [`Instrument::take_keys`], [`Instrument::tick`],
//! [`Instrument::mcp`], [`Instrument::finish_tick`], [`Instrument::undo`] or
//! [`Instrument::redo`], [`Instrument::apply_keys`], what the user did in the top
//! bar, then the page of the tab. The engine is not here: see [`crate::engine`].

use std::path::Path;

use eframe::egui;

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

pub enum Instrument {
    Rev2(Rev2),
}

impl Instrument {
    /// Its name and which optional parts it has. The shell leaves out what it
    /// lacks.
    pub fn info(&self) -> &'static InstrumentInfo {
        match self {
            Self::Rev2(_) => &Rev2::INFO,
        }
    }

    /// The engine to start the audio with: which one, and what of its settings
    /// needs a new session. The shell adds devices and sample rate.
    pub fn render_options(&self) -> RenderOptions {
        match self {
            Self::Rev2(rev2) => RenderOptions::Rev2(rev2.engine_options()),
        }
    }

    /// The folder with its files.
    pub fn folder(&self) -> &Path {
        match self {
            Self::Rev2(rev2) => rev2.folder(),
        }
    }

    /// Once, after the MIDI inputs are open: connect the MIDI output of
    /// [`HostState::desktop`], and play the patch as it was left.
    pub fn start(&mut self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.start(host),
        }
    }

    /// A new session plays, and its engine knows nothing yet: send it the live
    /// patch, the engine settings and the master volume, or silence while muted.
    /// The instrument's MIDI output gets the patch again only after a restart.
    pub fn audio_started(&mut self, host: &HostState, session: NewSession) {
        match self {
            Self::Rev2(rev2) => rev2.audio_started(host, session),
        }
    }

    /// A key of the computer keyboard went down or up: play it on the engine and
    /// on the instrument's MIDI output.
    pub fn note(&self, note: KeyboardNote) {
        match self {
            Self::Rev2(rev2) => rev2.note(note),
        }
    }

    /// Stop All: end every note, whoever started it, on the engine and on the
    /// MIDI output, where pedals, wheels and the sequencer come to rest too.
    pub fn stop_all(&self) {
        match self {
            Self::Rev2(rev2) => rev2.stop_all(),
        }
    }

    /// After every change of the MIDI inputs, which has been made already: end what
    /// they held and cannot end themselves any more.
    pub fn midi_inputs_changed(&self, changes: &InputChanges) {
        match self {
            Self::Rev2(rev2) => rev2.midi_inputs_changed(changes),
        }
    }

    /// The user set [`HostState::master_volume`]: pass it to the engine and to
    /// the hardware. While muted, neither.
    pub fn master_volume_changed(&self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.master_volume_changed(host),
        }
    }

    /// The user chose what to hear: silence the engine or give it its volume
    /// back, by [`HostState::synth_muted`]. The hardware keeps its volume.
    pub fn mute_changed(&self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.mute_changed(host),
        }
    }

    /// The voices for the status bar, and whether a sequence plays, which makes
    /// the window draw at full rate.
    pub fn status(&self) -> EngineStatus {
        match self {
            Self::Rev2(rev2) => rev2.status(),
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
        }
    }

    /// Once a frame, before drawing, also while the window is hidden: take what
    /// the engine and MIDI sent, and keep the history. A master volume from MIDI
    /// goes into `host`.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        match self {
            Self::Rev2(rev2) => rev2.tick(ctx, host),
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
        }
    }

    /// What it tells MCP clients without its live patch, on their threads.
    pub fn guide(&self) -> Guide {
        match self {
            Self::Rev2(_) => Guide::Rev2,
        }
    }

    /// The rest of the tick, after the MCP tools: do what waits, and send what the
    /// frame left for the MIDI output.
    pub fn finish_tick(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.finish_tick(ctx, host),
        }
    }

    /// Go back one step in the patch history, and play what comes.
    pub fn undo(&mut self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.undo(host),
        }
    }

    /// Go forward again.
    pub fn redo(&mut self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.redo(host),
        }
    }

    /// Do what the keys of [`Self::take_keys`] ask for, before the page is drawn,
    /// so that this frame shows it. Those of the patch browser wait for its panel.
    pub fn apply_keys(&mut self, ctx: &egui::Context) {
        match self {
            Self::Rev2(rev2) => rev2.apply_keys(ctx),
        }
    }

    /// Draw the bars and modules of the sound.
    pub fn sound_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.sound_tab(ui, host),
        }
    }

    /// Draw the sequencer. Called only with [`InstrumentInfo::sequencer`].
    pub fn sequencer_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.sequencer_tab(ui, host),
        }
    }

    /// Draw the instrument's own settings, below those of the app and its name.
    /// Its lists are `list_height` high, side by side, so that the page fills the
    /// window.
    pub fn settings_tab(&mut self, ui: &mut egui::Ui, list_height: f32) {
        match self {
            Self::Rev2(rev2) => rev2.settings_tab(ui, list_height),
        }
    }

    /// Whether a setting of its own needs a new audio session, which gets
    /// [`Self::render_options`] then.
    pub fn audio_pending(&self) -> bool {
        match self {
            Self::Rev2(rev2) => rev2.audio_pending(),
        }
    }

    /// How its MIDI output and the clock are doing, asked while the Settings page is
    /// open.
    pub fn midi_state(&self) -> MidiState {
        match self {
            Self::Rev2(rev2) => rev2.midi_state(),
        }
    }

    /// The user chose a MIDI output, or none: connect it. The same one again tries
    /// again.
    pub fn connect_midi_output(&self, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.connect_midi_output(host),
        }
    }

    /// After each frame of the Settings page: follow the clock and the output's
    /// channel of [`HostState::desktop`], which were `previous` before. The inputs
    /// have followed already.
    pub fn follow_midi_settings(&self, host: &HostState, previous: &MidiSettings) {
        match self {
            Self::Rev2(rev2) => rev2.follow_midi_settings(host, previous),
        }
    }

    /// What draws its [`InstrumentInfo::analysis_tabs`]. The analysis window is
    /// drawn outside the frame of the main window, where the instrument cannot be
    /// borrowed, so this is a handle on what they show.
    pub fn analysis_views(&self) -> AnalysisViews {
        match self {
            Self::Rev2(rev2) => AnalysisViews::Rev2(rev2.analysis_views()),
        }
    }

    /// Every half minute and at the end: write the live patch, the history and the
    /// instrument's settings, each only if it changed.
    pub fn save(&mut self) {
        match self {
            Self::Rev2(rev2) => rev2.save(),
        }
    }

    /// The app closes, and saves after this: stop on the patch being browsed, end
    /// what is held on the MIDI output, and close it.
    pub fn close(&mut self) {
        match self {
            Self::Rev2(rev2) => rev2.close(),
        }
    }
}

/// The analysis views of an instrument, apart from it.
pub enum AnalysisViews {
    Rev2(rev2::AnalysisViews),
}

impl AnalysisViews {
    /// Draws the tab with index `tab` of [`InstrumentInfo::analysis_tabs`].
    pub fn show(&self, ui: &mut egui::Ui, tab: usize) {
        match self {
            Self::Rev2(views) => views.show(ui, tab),
        }
    }
}
