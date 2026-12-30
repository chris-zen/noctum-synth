//! The window of the app around the selected instrument.
//!
//! The shell owns what is one for all instruments: the window and its bars, the
//! audio session, the MIDI inputs, the MCP server, the analysis window, the computer
//! keyboard, the master volume and what the speakers play. The instrument draws the
//! pages and does the rest, in the order that [`crate::instrument`] describes.
//!
//! To select another instrument is to start the audio again with another engine, which
//! takes a moment. Meanwhile the new one is on the screen already, and nothing plays it:
//! [`App::select`] begins, and [`App::sync_applied_audio`] ends it, or goes back to the
//! instrument whose engine plays if the new one could not be built.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui;
use parking_lot::Mutex;

use tokio::sync::oneshot;

use noctum_desktop_core::{
    analysis::real_time::{self, RealTimeViewConfig},
    audio::{AppliedAudioConfig, AudioConfig, AudioManager},
    computer_keyboard::ComputerKeyboard,
    device::{DeviceHost, DevicePanel},
    host::{HostState, NewSession, Tab, WindowSettings},
    render::RenderBridge,
    viewport::{DeferredViewport, RootViewport},
};
use noctum_protocol::link::diff::Param;

use crate::{
    engine::{EngineLinks, RenderOptions, audio_config},
    instrument::{Instrument, InstrumentKind, Instruments},
    mcp::{Answer, AppOp, McpServer, Request},
    midi::MidiInputs,
    ui::{
        analysis::{self, AnalysisState},
        settings,
        status_bar::status_bar,
        top_bar::{Used, top_bar},
    },
};

pub const APP_TITLE: &str = "Noctum";
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);
/// How soon a lower volume is saved, at the latest.
const VOLUME_SAVE_INTERVAL: Duration = Duration::from_secs(1);
const ACTIVE_REPAINT_INTERVAL: Duration = Duration::from_millis(16);
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(33);

pub struct App {
    /// The first to go at the end, so that nothing plays an instrument that does.
    midi_inputs: MidiInputs,
    /// The selected one, and those that wait.
    pub(crate) instrument: Instruments,
    mcp: McpServer,
    /// A Noctum device over MIDI.
    device: DevicePanel,
    pub(crate) host: HostState,
    audio_manager: AudioManager<RenderOptions>,
    /// The devices and the rate of the session that plays, which the next instrument
    /// gets too. The command line may have chosen them, and a change on the Settings
    /// page may wait for Apply.
    devices: AudioConfig<()>,
    /// Whether [`Self::devices`] have been replaced and the session has not started yet.
    new_devices: bool,
    /// Tells which engine plays.
    links: EngineLinks,
    /// Whether the selected instrument waits for its engine.
    switching: bool,
    /// Why the last instrument that was chosen could not be.
    switch_error: Option<String>,
    /// An MCP client that asked for the switch, and waits for its end.
    switch_asked_by: Option<oneshot::Sender<Result<Answer, String>>>,
    /// The host's part of the audio callback: input, analysis blocks, times.
    render: RenderBridge,
    theme_dark: bool,
    analysis: Arc<Mutex<AnalysisState>>,
    analysis_viewport: DeferredViewport,
    main_viewport: RootViewport,
    keyboard: ComputerKeyboard,
    /// Whether a text field of the main window has keyboard focus.
    text_field_focused: bool,
    last_autosave: Instant,
    last_volume_save: Instant,
}

/// The audio, which plays already when the window opens.
pub struct Audio {
    pub links: EngineLinks,
    pub manager: AudioManager<RenderOptions>,
    pub render: RenderBridge,
    /// The devices and the rate that it was started with.
    pub devices: AudioConfig<()>,
}

impl App {
    /// The selected one of `instrument` was started with `host`, and `midi_inputs` play
    /// it. The settings of `host` say how the app was left. `audio` plays already.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        instrument: Instruments,
        midi_inputs: MidiInputs,
        mut host: HostState,
        audio: Audio,
    ) -> Self {
        let Audio {
            links,
            manager: audio_manager,
            render,
            devices,
        } = audio;
        let mut keyboard = ComputerKeyboard::new(host.desktop.window.computer_keyboard);
        keyboard.set_pads(instrument.info().pads);
        // Before the first keys are taken for the tab.
        host.fit_tab(instrument.info());
        let window = &host.desktop.window;
        let theme_dark = host.desktop.dark_theme;
        cc.egui_ctx.set_visuals(visuals(theme_dark));

        render.set_input_enabled(host.monitor.input_enabled());
        render.set_analysis_enabled(window.analysis_open);

        let mut analysis = AnalysisState {
            view: window.analysis_view.clone(),
            ..AnalysisState::default()
        };
        window.real_time.apply_to(&mut analysis.real_time);

        let mut mcp = McpServer::new(&instrument);
        if host.desktop.mcp.enabled {
            mcp.apply(&host.desktop.mcp, &cc.egui_ctx);
        }

        Self {
            theme_dark,
            analysis: Arc::new(Mutex::new(analysis)),
            analysis_viewport: DeferredViewport::from_config(
                "analysis",
                "Analysis",
                [600.0, 500.0],
                window.analysis_open,
                window.analysis_viewport,
            ),
            main_viewport: RootViewport::from_config(window.main_viewport),
            keyboard,
            instrument,
            midi_inputs,
            mcp,
            device: DevicePanel::default(),
            host,
            audio_manager,
            devices,
            new_devices: false,
            links,
            switching: false,
            switch_error: None,
            switch_asked_by: None,
            render,
            text_field_focused: false,
            last_autosave: Instant::now(),
            last_volume_save: Instant::now(),
        }
    }

    /// Has another instrument play, unless the last switch is not over yet. The one
    /// that is left keeps its patch as it is, with its history.
    fn select(&mut self, ctx: &egui::Context, kind: InstrumentKind) {
        if self.switching || self.host.audio.applying {
            return;
        }
        if kind == self.instrument.selected() {
            // The settings may name one that this build does not have.
            self.host.desktop.instrument = Some(kind.info().folder.to_owned());
            return;
        }
        for note in self.keyboard.let_go() {
            self.instrument.note(note);
        }
        // What the inputs brought until now is still for the old one.
        self.midi_inputs.hold();
        self.instrument.tick(ctx, &mut self.host);
        self.instrument.leave();
        self.instrument.save();
        self.switch_error = None;
        self.point_to(kind);
        self.start_engine();
    }

    /// Makes `kind` the instrument on the screen and in the settings of the inputs.
    fn point_to(&mut self, kind: InstrumentKind) {
        self.instrument.select(kind);
        self.keyboard.set_pads(kind.info().pads);
        self.midi_inputs.follow(&self.host.desktop.midi, kind);
        self.mcp.select(kind);
        self.host.fit_tab(kind.info());
    }

    /// Starts the audio with the engine of the selected instrument, on the devices
    /// that play.
    fn start_engine(&mut self) {
        let options = self.instrument.render_options();
        self.audio_manager
            .apply(audio_config(&self.devices, options));
        self.switching = true;
        self.host.audio.applying = true;
    }

    fn sync_applied_audio(&mut self, ctx: &egui::Context) {
        let applied = self.audio_manager.applied();
        if self.switching {
            self.end_switch(ctx, applied);
            return;
        }
        let Some(session) = self.host.follow_audio(applied) else {
            return;
        };
        if std::mem::take(&mut self.new_devices) && session != NewSession::Recovered {
            self.devices = self.host.audio_in_use.clone();
        }
        self.follow_sample_rate();
        if self.other_engine_plays() {
            // The device is back, after a switch that found none. The audio thread
            // starts the engine that played last.
            self.midi_inputs.hold();
            self.instrument.leave();
            self.start_engine();
            return;
        }
        self.instrument.audio_started(&self.host, session);
    }

    /// Ends a switch once `applied` says that the audio started or could not.
    fn end_switch(&mut self, ctx: &egui::Context, applied: AppliedAudioConfig) {
        let started = applied.generation != self.host.audio.generation;
        let over = !applied.applying
            && (!started || !self.other_engine_plays() || applied.error.is_some());
        self.host.audio = applied;
        if !over {
            // Also if a device came back just before the engine was asked for: that
            // session is the old one's, and the new one's is still to come.
            self.host.audio.applying = true;
            return;
        }
        self.switching = false;
        self.follow_sample_rate();

        let chosen = self.instrument.info();
        let went_back = started && self.other_engine_plays();
        if let Some(error) = &self.host.audio.error
            && (went_back || !started)
        {
            self.switch_error = Some(format!("{} could not start: {error}", chosen.name));
        }
        match self.links.built() {
            Some(built) if went_back => self.point_to(built),
            // Without any audio the choice stands.
            _ => self.host.desktop.instrument = Some(chosen.folder.to_owned()),
        }

        // What it heard last before it was left.
        self.instrument.tick(ctx, &mut self.host);
        self.instrument.start(&self.host);
        if started {
            self.instrument.audio_started(&self.host, NewSession::First);
        }
        self.midi_inputs.play(self.instrument.selected());
        self.host.desktop.save();

        if let Some(client) = self.switch_asked_by.take() {
            let what_plays = match self.links.built() {
                Some(_) if went_back => {
                    let name = self.instrument.info().name;
                    format!("{name} is selected again and plays.")
                }
                _ => plays_with_a_device(self.instrument.selected()),
            };
            let _ = client.send(match &self.switch_error {
                Some(error) => Err(format!("{error}. {what_plays}")),
                None => Ok(Answer::Selected),
            });
        }
    }

    /// Follows the device: what it sent, and live edit while that is on.
    fn follow_device(&mut self, ctx: &egui::Context) {
        if self.switching {
            return;
        }
        let shown = self.instrument.device();
        let mut live = ShownInstrument {
            instrument: &mut self.instrument,
            host: &self.host,
        };
        self.device.tick(shown, &mut live);
        self.device.windows(ctx);
        if self.device.is_live() {
            ctx.request_repaint_after(ACTIVE_REPAINT_INTERVAL);
        }
    }

    /// Answers every call of an MCP client that waits, in the order they came. During a
    /// switch they wait on, for the instrument that they are about does not play yet.
    fn answer_mcp(&mut self, ctx: &egui::Context) {
        while !self.switching
            && let Some(Request { op, reply }) = self.mcp.next_request()
        {
            let selected = self.instrument.selected();
            let answer = match op {
                AppOp::Select(_) if self.host.audio.applying => {
                    Err("The audio is starting. Try again in a moment.".to_owned())
                }
                AppOp::Select(kind) if kind == selected && self.other_engine_plays() => {
                    Err(plays_with_a_device(kind))
                }
                AppOp::Select(kind) if kind == selected => Ok(Answer::Selected),
                AppOp::Select(kind) => {
                    self.switch_asked_by = Some(reply);
                    self.select(ctx, kind);
                    return;
                }
                AppOp::Instrument { of, .. } if of != selected => {
                    Ok(Answer::OtherSelected(selected))
                }
                AppOp::Instrument { op, .. } => self
                    .instrument
                    .mcp(&mut self.host, op)
                    .map(Answer::Instrument),
                AppOp::ApplyAttempt(attempt) if attempt.kind() != selected => {
                    Ok(Answer::OtherSelected(selected))
                }
                AppOp::ApplyAttempt(attempt) => self
                    .instrument
                    .apply_attempt(&mut self.host, *attempt)
                    .map(Answer::Instrument),
            };
            let _ = reply.send(answer);
        }
    }

    /// Whether the engine that was built last is of another instrument than the
    /// selected one.
    fn other_engine_plays(&self) -> bool {
        let built = self.links.built();
        built.is_some_and(|built| built != self.instrument.selected())
    }

    fn follow_sample_rate(&mut self) {
        let applied = &self.host.audio;
        if applied.sample_rate > 0 {
            self.analysis.lock().real_time.sample_rate = applied.sample_rate as f32;
        }
    }

    fn persist(&mut self) {
        let analysis = self.analysis.lock();
        self.host.desktop.window = WindowSettings {
            tab: self.host.tab_to_save(),
            main_viewport: self.main_viewport.geometry(),
            analysis_open: self.analysis_viewport.open,
            analysis_viewport: self.analysis_viewport.geometry(),
            analysis_view: analysis.view.clone(),
            real_time: RealTimeViewConfig::from_state(&analysis.real_time),
            monitor: self.host.monitor,
            computer_keyboard: self.keyboard.enabled,
        };
        drop(analysis);
        self.host.desktop.master_volume = self.host.master_volume;
        if !self.switching {
            let folder = self.instrument.info().folder;
            self.host
                .desktop
                .instrument
                .get_or_insert_with(|| folder.to_owned());
        }
        self.instrument.save();
        self.host.desktop.save();
    }

    /// Does not leave a lower volume to the autosave: after a crash the app would
    /// start louder than it was.
    fn save_lower_volume(&mut self) {
        let volume = self.host.master_volume;
        if volume < self.host.desktop.master_volume
            && self.last_volume_save.elapsed() >= VOLUME_SAVE_INTERVAL
        {
            self.host.desktop.master_volume = volume;
            self.host.desktop.save();
            self.last_volume_save = Instant::now();
        }
    }

    /// Passes on what the user did in the top bar.
    fn answer(&mut self, ctx: &egui::Context, used: Used) {
        if used.stop_all {
            self.instrument.stop_all();
        }
        if used.master_volume {
            self.instrument.master_volume_changed(&self.host);
        }
        if used.source {
            self.instrument.mute_changed(&self.host);
        }
        self.render
            .set_input_enabled(self.host.monitor.input_enabled());
        if let Some(kind) = used.instrument {
            self.select(ctx, kind);
        }
    }

    /// Starts the audio again if the page just drawn asked for it, and takes on
    /// its theme.
    fn follow_settings(&mut self, ctx: &egui::Context) {
        // One after the other: a switch keeps the devices.
        if !self.switching && std::mem::take(&mut self.host.restart_audio) {
            let options = self.instrument.render_options();
            self.audio_manager
                .apply(self.host.desktop.audio_config(options));
            self.new_devices = true;
            self.switch_error = None;
        }
        if self.host.desktop.dark_theme != self.theme_dark {
            self.theme_dark = self.host.desktop.dark_theme;
            ctx.set_visuals(visuals(self.theme_dark));
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.persist();
        self.instrument.close();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let main_window = input.viewport_id == egui::ViewportId::ROOT;
        let typing = main_window && self.text_field_focused;
        if main_window {
            self.instrument.take_keys(ctx, input, typing, &self.host);
        }
        for note in self.keyboard.handle(input, typing) {
            if !self.switching {
                self.instrument.note(note);
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render
            .set_analysis_enabled(self.analysis_viewport.open);
        self.sync_applied_audio(ctx);
        // Drained also while nobody looks, to leave no old blocks behind.
        let audio_blocks = self.render.drain_audio_blocks();
        if self.analysis_viewport.open {
            real_time::feed_audio(&mut self.analysis.lock().real_time, audio_blocks);
        }
        self.main_viewport.drive(ctx);

        // Before the instrument, which connects its output again.
        let changes = self.midi_inputs.tick();
        self.instrument.midi_inputs_changed(&changes);
        self.instrument.tick(ctx, &mut self.host);
        self.follow_device(ctx);
        self.answer_mcp(ctx);
        self.instrument.finish_tick(ctx, &self.host);

        if self.last_autosave.elapsed() >= AUTOSAVE_INTERVAL {
            self.persist();
            self.last_autosave = Instant::now();
        }
        self.save_lower_volume();

        let analysis = self.analysis.clone();
        let info = self.instrument.info();
        let views = self.instrument.analysis_views();
        self.analysis_viewport.show_deferred(ctx, move |ui| {
            analysis::show(ui, &mut analysis.lock(), info, &views);
        });

        let sequencing = self.instrument.status().sequencing;
        ctx.request_repaint_after(if sequencing || self.analysis_viewport.open {
            ACTIVE_REPAINT_INTERVAL
        } else {
            IDLE_REPAINT_INTERVAL
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.text_field_focused {
            // Redo first: undo would match its keys too.
            if ui.input_mut(|input| input.consume_shortcut(&REDO)) {
                self.instrument.redo(&self.host);
            } else if ui.input_mut(|input| input.consume_shortcut(&UNDO)) {
                self.instrument.undo(&self.host);
            }
        }
        self.instrument.apply_keys(ui.ctx(), &self.host);

        let used = top_bar(
            ui,
            self.instrument.info(),
            &mut self.host,
            &mut self.analysis_viewport.open,
            &mut self.keyboard,
        );
        self.answer(ui.ctx(), used);
        let error = self.switch_error.as_deref();
        status_bar(ui, self.instrument.status(), self.render.metrics(), error);

        egui::CentralPanel::default().show_inside(ui, |ui| match self.host.tab {
            Tab::Sound => self.instrument.sound_tab(ui, &self.host),
            Tab::Sequencer => self.instrument.sequencer_tab(ui, &self.host),
            Tab::Settings => settings::show(
                ui,
                &mut self.instrument,
                &mut self.midi_inputs,
                &mut self.mcp,
                &mut self.device,
                &mut self.host,
            ),
        });
        self.follow_settings(ui.ctx());
        self.text_field_focused = ui.ctx().text_edit_focused();
    }
}

/// The selected instrument, as the device panel changes it.
struct ShownInstrument<'a> {
    instrument: &'a mut Instrument,
    host: &'a HostState,
}

impl DeviceHost for ShownInstrument<'_> {
    fn program(&self) -> Result<Vec<u8>, String> {
        self.instrument.device_program()
    }

    fn load(&mut self, program: &[u8]) -> Result<(), String> {
        self.instrument.load_device_program(self.host, program)
    }

    fn turn(&mut self, param: Param) {
        self.instrument
            .apply_device_param(param.layer, param.position, param.value);
    }
}

/// Tells an MCP client why it hears nothing.
fn plays_with_a_device(kind: InstrumentKind) -> String {
    let name = kind.info().name;
    format!("{name} is selected, and plays once there is an audio device.")
}

const UNDO: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
const REDO: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
    egui::Key::Z,
);

fn visuals(dark: bool) -> egui::Visuals {
    if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    }
}
