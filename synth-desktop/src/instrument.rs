//! The instruments of the app, as the shell uses them.
//!
//! Each instrument is a crate with a struct whose methods have these names, and
//! a variant here. Every method is one `match`, so the compiler lists what a new
//! instrument has to answer. All of them run on the UI thread, and only for the
//! instrument that is selected.
//!
//! The order of a frame: [`Instrument::take_keys`], [`Instrument::tick`],
//! [`Instrument::undo`] or [`Instrument::redo`], [`Instrument::apply_keys`], what
//! the user did in the top bar, then the page of the tab. The engine is not here:
//! see [`crate::engine`].

use eframe::egui;

use synth_desktop_core::{
    computer_keyboard::KeyboardNote,
    config::MidiSettings,
    host::{EngineStatus, HostState, InstrumentInfo, NewSession},
    settings::{McpState, MidiState},
};
use synth_desktop_prophet_rev2::{self as rev2, Rev2};

use crate::engine::RenderOptions;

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

    /// Once, after the MIDI inputs are open: connect the MIDI output of
    /// [`HostState::desktop`], play the patch as it was left, and start the MCP
    /// server if it is on.
    pub fn start(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.start(ctx, host),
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
    /// MIDI output.
    pub fn stop_all(&self) {
        match self {
            Self::Rev2(rev2) => rev2.stop_all(),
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
    /// the engine, MIDI and MCP clients sent, keep the history, and do what
    /// waits. A master volume from MIDI or a tool goes into `host`.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        match self {
            Self::Rev2(rev2) => rev2.tick(ctx, host),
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

    /// How the MCP server is doing, and whether it runs with other settings than
    /// those of [`HostState::desktop`].
    pub fn mcp_state(&self, host: &HostState) -> McpState {
        match self {
            Self::Rev2(rev2) => rev2.mcp_state(host),
        }
    }

    /// Start, restart or stop the MCP server, by [`HostState::desktop`].
    pub fn apply_mcp(&mut self, ctx: &egui::Context, host: &HostState) {
        match self {
            Self::Rev2(rev2) => rev2.apply_mcp(ctx, host),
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

    /// The app closes, and saves after this: stop on the patch being browsed, and
    /// end the notes on the MIDI output.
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
