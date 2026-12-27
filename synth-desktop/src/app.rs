//! The window of the app around the selected instrument.
//!
//! The shell owns what is one for all instruments: the window and its bars, the
//! audio session, the analysis window, the computer keyboard, the master volume
//! and what the speakers play. The instrument draws the pages and does the rest,
//! in the order that [`crate::instrument`] describes.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui;
use parking_lot::Mutex;

use synth_desktop_core::{
    analysis::real_time::{self, RealTimeViewConfig},
    audio::AudioManager,
    computer_keyboard::ComputerKeyboard,
    host::{HostState, Tab, WindowSettings},
    render::RenderBridge,
    viewport::{DeferredViewport, RootViewport},
};

use crate::{
    engine::RenderOptions,
    instrument::Instrument,
    ui::{
        analysis::{self, AnalysisState},
        status_bar::status_bar,
        top_bar::{Used, command_row, tab_bar},
    },
};

pub const APP_TITLE: &str = "Noctum";
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);
const ACTIVE_REPAINT_INTERVAL: Duration = Duration::from_millis(16);
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(33);

pub struct App {
    instrument: Instrument,
    host: HostState,
    audio_manager: AudioManager<RenderOptions>,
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
}

impl App {
    /// `host` is what `instrument` was made with, and `window` how the app was
    /// left.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        instrument: Instrument,
        host: HostState,
        audio_manager: AudioManager<RenderOptions>,
        render: RenderBridge,
        window: WindowSettings,
    ) -> Self {
        let theme_dark = host.desktop.dark_theme;
        cc.egui_ctx.set_visuals(visuals(theme_dark));

        render.set_input_enabled(host.monitor.input_enabled());
        render.set_analysis_enabled(window.analysis_open);

        let mut analysis = AnalysisState {
            tab: window.analysis_tab,
            ..AnalysisState::default()
        };
        window.real_time.apply_to(&mut analysis.real_time);
        if host.audio.sample_rate > 0 {
            analysis.real_time.sample_rate = host.audio.sample_rate as f32;
        }

        Self {
            instrument,
            host,
            audio_manager,
            render,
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
            keyboard: ComputerKeyboard::new(window.computer_keyboard),
            text_field_focused: false,
            last_autosave: Instant::now(),
        }
    }

    fn sync_applied_audio(&mut self) {
        if !self.host.follow_audio(self.audio_manager.applied()) {
            return;
        }
        let applied = &self.host.audio;
        if applied.sample_rate > 0 {
            self.analysis.lock().real_time.sample_rate = applied.sample_rate as f32;
        }
        if applied.error.is_none() {
            self.instrument.audio_started(&self.host);
        }
    }

    fn persist(&mut self) {
        let analysis = self.analysis.lock();
        let window = WindowSettings {
            tab: self.host.tab,
            main_viewport: self.main_viewport.geometry(),
            analysis_open: self.analysis_viewport.open,
            analysis_viewport: self.analysis_viewport.geometry(),
            analysis_tab: analysis.tab,
            real_time: RealTimeViewConfig::from_state(&analysis.real_time),
            monitor: self.host.monitor,
            computer_keyboard: self.keyboard.enabled,
        };
        drop(analysis);
        self.instrument.remember_window(window);
        self.instrument.save();
        self.host.desktop.save();
    }

    /// Passes on what the user did in the top bar.
    fn answer(&mut self, used: Used) {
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
    }

    /// Starts the audio again if the page just drawn asked for it, and takes on
    /// its theme.
    fn follow_settings(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.host.restart_audio) {
            let options = self.instrument.render_options();
            self.audio_manager
                .apply(self.host.desktop.audio_config(options));
        }
        if self.host.desktop.dark_theme != self.theme_dark {
            self.theme_dark = self.host.desktop.dark_theme;
            ctx.set_visuals(visuals(self.theme_dark));
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.instrument.close();
        self.persist();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let main_window = input.viewport_id == egui::ViewportId::ROOT;
        let typing = main_window && self.text_field_focused;
        if main_window {
            self.instrument.take_keys(ctx, input, typing, &self.host);
        }
        for note in self.keyboard.handle(input, typing) {
            self.instrument.note(note);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render
            .set_analysis_enabled(self.analysis_viewport.open);
        self.sync_applied_audio();
        // Drained also while nobody looks, to leave no old blocks behind.
        let audio_blocks = self.render.drain_audio_blocks();
        if self.analysis_viewport.open {
            real_time::feed_audio(&mut self.analysis.lock().real_time, audio_blocks);
        }
        self.main_viewport.drive(ctx);

        self.instrument.tick(ctx, &mut self.host);

        if self.last_autosave.elapsed() >= AUTOSAVE_INTERVAL {
            self.persist();
            self.last_autosave = Instant::now();
        }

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
        self.instrument.apply_keys(ui.ctx());

        tab_bar(ui, &mut self.host.tab);
        status_bar(ui, self.instrument.status(), self.render.metrics());

        egui::CentralPanel::default().show_inside(ui, |ui| match self.host.tab {
            Tab::Sound => {
                let used = command_row(
                    ui,
                    &mut self.host,
                    &mut self.analysis_viewport.open,
                    &mut self.keyboard,
                );
                self.answer(used);
                ui.add_space(6.0);
                self.instrument.sound_tab(ui, &self.host);
            }
            Tab::Sequencer => self.instrument.sequencer_tab(ui, &self.host),
            Tab::Settings => self.instrument.settings_tab(ui, &mut self.host),
        });
        self.follow_settings(ui.ctx());
        self.text_field_focused = ui.ctx().text_edit_focused();
    }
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
