use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui;
use parking_lot::Mutex;

use synth_core::{
    MeasuredBankId,
    dsp::{BandlimitingMethod, FilterType},
};
use synth_prophet::rev2::{LayerId, Program, SourceEngineKind};

use synth_desktop_core::{
    computer_keyboard::{ComputerKeyboard, KeyboardNote},
    config::{DesktopSettings, SettingsFile},
    library::{ItemKind, LibraryPath},
    midi::MidiInputEntry,
    patches::history::Source,
    render::{AudioMetrics, Monitor, RenderBridge},
    viewport::{DeferredViewport, RootViewport},
};

use crate::{
    audio_render::AudioManager,
    config::Config,
    engine::{MidiUiUpdate, SynthEngineBridge},
    mcp::{
        McpServerManager,
        bridge::McpRequest,
        buffers::Buffers,
        dispatch::{self, McpContext},
    },
    midi::{self, MidiInputManager},
    patch_format::History,
    patch_player::{self, PatchDeck, Rev2Player},
    patch_store,
    ui::{
        analysis::{self, AnalysisState, config::AnalysisConfig},
        params::{self, ParamsState},
        pattern_view::{self, PatternKey, PatternView},
        sequencer_view,
        settings_view::{self, AudioBaseline},
    },
};

pub(crate) const APP_TITLE: &str = "Noctum";
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);
const ACTIVE_REPAINT_INTERVAL: Duration = Duration::from_millis(16);
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(33);

#[derive(PartialEq, Eq, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    #[default]
    Parameters,
    Sequencer,
    Settings,
}

pub struct App {
    pub engine: SynthEngineBridge,
    /// The host's part of the audio callback: input, analysis blocks, times.
    render: RenderBridge,
    pub active_tab: Tab,
    pub theme_dark: bool,
    pub analysis: Arc<Mutex<AnalysisState>>,
    pub analysis_viewport: DeferredViewport,
    pub main_viewport: RootViewport,
    pub params_state: ParamsState,
    pub pattern_view: PatternView,
    /// Whether this frame's input had the key for play and stop.
    play_key: bool,
    /// Keys of the pattern editor, likewise.
    pattern_keys: Vec<PatternKey>,
    /// The live program with its library, history and browser.
    pub deck: PatchDeck,
    pub edit_layer: LayerId,
    pub midi_inputs: MidiInputManager,
    /// The last received program that could not be stored, and what the patch bar
    /// was told, to take that back once it is stored.
    failed_import: Option<(LibraryPath, String)>,
    filter_type: Arc<Mutex<FilterType>>,
    config: Config,
    /// Settings shared by every instrument app, saved in `desktop.json`.
    desktop: SettingsFile<DesktopSettings>,
    audio_manager: AudioManager,
    audio_baseline: AudioBaseline,
    applied_audio_generation: u64,
    last_autosave: Instant,
    monitor: Monitor,
    keyboard: ComputerKeyboard,
    /// Whether a text field of the main window has keyboard focus.
    text_field_focused: bool,
    mcp: McpServerManager,
    /// Patches the MCP server created this session; it may save them again.
    mcp_created_patches: BTreeSet<String>,
    /// Working copies the AI edits and compares before applying one.
    mcp_buffers: Buffers,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        engine: SynthEngineBridge,
        render: RenderBridge,
        audio_manager: AudioManager,
        midi_port: Option<String>,
        mut config: Config,
        desktop: SettingsFile<DesktopSettings>,
    ) -> Self {
        let theme_dark = desktop.dark_theme;

        cc.egui_ctx.set_visuals(if theme_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });

        let audio_baseline = AudioBaseline::from_settings(&desktop, &config.settings);
        let applied_audio_generation = audio_manager.applied().generation;
        let filter_type = Arc::new(Mutex::new(config.filter_type));

        let mut midi_inputs =
            MidiInputManager::new(engine.control.clone(), engine.control.midi_output());
        if let Some(port) = midi_port
            && !config
                .settings
                .midi
                .inputs
                .iter()
                .any(|entry| entry.port == port)
        {
            config.settings.midi.inputs.push(MidiInputEntry::new(port));
        }
        config.settings.midi.normalize();
        midi_inputs.sync(
            &config.settings.midi.inputs,
            config.settings.midi.clock_source.as_deref(),
            config.settings.midi.clock_mode,
        );
        engine
            .control
            .set_midi_clock_mode(config.settings.midi.clock_mode);
        engine.control.set_multi_mode(config.settings.multi_mode());
        engine
            .control
            .set_midi_output_clock_mode(config.settings.midi.output_clock_mode);
        engine
            .control
            .midi_output()
            .set_channel(config.settings.midi.output_channel);
        engine
            .control
            .set_midi_output_port(config.settings.midi.output_port.as_deref());
        render.set_input_enabled(config.monitor.input_enabled());
        render.set_analysis_enabled(config.analysis_open);

        let mut analysis = AnalysisState::default();
        config.analysis.apply_to(&mut analysis);
        let applied = audio_manager.applied();
        if applied.sample_rate > 0 {
            analysis.real_time.sample_rate = applied.sample_rate as f32;
        }

        let deck = PatchDeck::new(
            patch_store::open(),
            History::load(&crate::config::app_dir().unwrap_or_default()),
            config.browser.clone(),
            Program::default(),
        );
        let mut params_state = ParamsState::default();
        let (source_engine, blep_method, measured_bank) = restore_oscillator_selection(&config);
        params_state.source_engine = source_engine;
        params_state.blep_method = blep_method;
        params_state.measured_bank = measured_bank;
        let monitor = config.monitor;
        let keyboard = ComputerKeyboard::new(config.computer_keyboard);
        engine
            .control
            .load_program_respecting_mute(&deck.patch, monitor.synth_muted());
        engine
            .control
            .set_reverb_algorithm(config.settings.reverb_algorithm);
        engine.control.set_blep_method(blep_method);
        engine.control.set_measured_bank(measured_bank);
        engine.control.set_source_engine(source_engine);

        let mut mcp = McpServerManager::new();
        if config.settings.mcp.enabled {
            mcp.apply(&config.settings.mcp, &cc.egui_ctx);
        }

        Self {
            engine,
            render,
            active_tab: config.active_tab,
            theme_dark,
            analysis: Arc::new(Mutex::new(analysis)),
            analysis_viewport: DeferredViewport::from_config(
                "analysis",
                "Analysis",
                [600.0, 500.0],
                config.analysis_open,
                config.analysis_viewport,
            ),
            main_viewport: RootViewport::from_config(config.main_viewport),
            params_state,
            pattern_view: PatternView::default(),
            play_key: false,
            pattern_keys: Vec::new(),
            deck,
            edit_layer: LayerId::A,
            filter_type,
            midi_inputs,
            config,
            desktop,
            audio_manager,
            audio_baseline,
            applied_audio_generation,
            failed_import: None,
            last_autosave: Instant::now(),
            monitor,
            keyboard,
            text_field_focused: false,
            mcp,
            mcp_created_patches: BTreeSet::new(),
            mcp_buffers: Buffers::default(),
        }
    }

    /// Answers queued MCP tool calls against the live patch.
    fn handle_mcp_requests(&mut self) {
        let requests = self.mcp.take_requests();
        if requests.is_empty() {
            return;
        }
        let sample_rate = self.audio_manager.applied().sample_rate;
        let mut filter_type = self.filter_type.lock();
        let mut library_changes = Vec::new();
        let mut ctx = McpContext {
            patch: &mut self.deck.patch,
            edit_layer: &mut self.edit_layer,
            patch_mgr: &mut self.deck.store,
            engine: &self.engine.control,
            params_state: &mut self.params_state,
            filter_type: &mut filter_type,
            muted: self.monitor.synth_muted(),
            filter_oversampling: self.config.settings.filter_oversampling,
            reverb_algorithm: self.config.settings.reverb_algorithm,
            sample_rate,
            render_threads: self.config.settings.render_threads,
            allow_overwrite: self.config.settings.mcp.allow_overwrite_patches,
            created_patches: &mut self.mcp_created_patches,
            buffers: &mut self.mcp_buffers,
            changes: &mut library_changes,
            live: true,
        };
        for McpRequest { op, reply } in requests {
            let tool = op.tool();
            let label = op.label().map(str::to_owned);
            let _ = reply.send(dispatch::handle(&mut ctx, op));
            self.deck.history.observe_labelled(
                ctx.patch,
                ctx.patch_mgr.loaded_name(),
                Source::Ai(tool.to_owned()),
                label.as_deref(),
            );
        }
        self.deck.library_changed(&library_changes);
    }

    fn sync_applied_audio(&mut self) {
        let applied = self.audio_manager.applied();
        if applied.generation == self.applied_audio_generation {
            return;
        }
        self.applied_audio_generation = applied.generation;
        if applied.sample_rate > 0 {
            self.analysis.lock().real_time.sample_rate = applied.sample_rate as f32;
        }
        if applied.error.is_none() {
            self.desktop.sample_rate = applied.sample_rate_setting;
            self.audio_baseline =
                AudioBaseline::from_settings(&self.desktop, &self.config.settings);
            self.engine.control.all_notes_off();
            self.engine.control.reload_program_preserving_edit(
                &self.deck.patch,
                self.edit_layer,
                self.monitor.synth_muted(),
            );
            if !self.monitor.synth_muted() {
                self.engine
                    .control
                    .set_master_volume_audio_only(self.params_state.master_volume);
            }
            self.engine
                .control
                .set_filter_oversampling(self.config.settings.filter_oversampling);
            self.engine
                .control
                .set_control_divisor(self.config.settings.control_divisor);
            self.engine
                .control
                .set_reverb_algorithm(self.config.settings.reverb_algorithm);
            self.engine
                .control
                .set_two_pole_self_oscillation(self.config.settings.two_pole_self_oscillation);
            self.engine
                .control
                .set_filter_output_saturation(self.config.settings.filter_output_saturation);
            self.engine
                .control
                .set_filter_type(*self.filter_type.lock());
            self.engine
                .control
                .set_source_engine(self.params_state.source_engine);
            self.engine
                .control
                .set_blep_method(self.params_state.blep_method);
            self.engine
                .control
                .set_measured_bank(self.params_state.measured_bank);
            self.engine
                .control
                .set_midi_clock_mode(self.config.settings.midi.clock_mode);
            self.engine
                .control
                .set_multi_mode(self.config.settings.multi_mode());
        }
    }

    fn persist(&mut self) {
        self.config.active_tab = self.active_tab;
        self.config.main_viewport = self.main_viewport.geometry();
        self.config.analysis_open = self.analysis_viewport.open;
        self.config.analysis_viewport = self.analysis_viewport.geometry();
        self.config.analysis = AnalysisConfig::from_state(&self.analysis.lock());
        self.config.filter_type = *self.filter_type.lock();
        self.config.monitor = self.monitor;
        self.config.computer_keyboard = self.keyboard.enabled;
        self.config.browser = self.deck.browser_settings().clone();
        self.config.settings.source_engine_id = self.params_state.source_engine.id().to_owned();
        self.config.settings.measured_bank_id = self.params_state.measured_bank.id().to_owned();
        self.config.settings.blep_method_id = Some(self.params_state.blep_method.id().to_owned());
        self.config.save();
        self.desktop.save();
        self.deck.persist();
    }

    fn apply_midi_ui_update(&mut self, update: MidiUiUpdate) {
        match update {
            MidiUiUpdate::Program(program) => {
                self.deck.patch = *program;
                self.edit_layer = LayerId::A;
            }
            MidiUiUpdate::ProgramChange(loaded) => patch_player::show_midi_program(
                &mut self.deck,
                &mut Rev2Player {
                    engine: &self.engine.control,
                    edit_layer: &mut self.edit_layer,
                    muted: self.monitor.synth_muted(),
                },
                *loaded,
            ),
            MidiUiUpdate::ProgramChangeFailed(error) => self.deck.store.last_error = Some(error),
            MidiUiUpdate::EditLayer(layer) => self.select_edit_layer(layer),
            MidiUiUpdate::LayerMode(mode) => self.deck.patch.mode = mode,
            MidiUiUpdate::SplitPoint(split_point) => self.deck.patch.set_split_point(split_point),
            MidiUiUpdate::MasterVolume(volume) => {
                if !self.monitor.synth_muted() {
                    self.params_state.master_volume = volume.clamp(0.0, 1.0);
                }
            }
            MidiUiUpdate::Param {
                target,
                param,
                value,
            } => {
                let Some(layer) = LayerId::from_target(target, self.edit_layer) else {
                    return;
                };
                self.deck.patch.layer_mut(layer).set_param(param, value);
            }
            MidiUiUpdate::Modulation {
                target,
                route,
                parameter,
            } => {
                let Some(layer) = LayerId::from_target(target, self.edit_layer) else {
                    return;
                };
                self.deck
                    .patch
                    .layer_mut(layer)
                    .set_modulation_param(route, parameter);
            }
            MidiUiUpdate::Patterns { layer, edits } => {
                let bank = self.deck.patch.patterns.layer_mut(layer);
                for edit in edits {
                    bank.apply(edit);
                }
            }
        }
    }

    fn select_edit_layer(&mut self, layer: LayerId) {
        if layer == self.edit_layer {
            return;
        }
        self.edit_layer = layer;
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        // Quitting on a patch is stopping on it.
        self.deck.keep_browsed();
        self.deck.history.settle();
        self.deck.record();
        self.engine.control.midi_output().release_notes();
        self.persist();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let main_window = input.viewport_id == egui::ViewportId::ROOT;
        let typing = main_window && self.text_field_focused;
        // The patch browser is on the Parameters tab, and takes the arrows first.
        if main_window && self.active_tab == Tab::Parameters {
            self.deck.take_keys(ctx, input, self.text_field_focused);
        }
        if main_window && !typing {
            let on_sequencer = self.active_tab == Tab::Sequencer;
            if on_sequencer {
                self.pattern_keys = pattern_view::take_keys(input);
            }
            // Elsewhere only if there is something to play.
            if on_sequencer || self.deck.patch.patterns.layer(self.edit_layer).has_rows() {
                self.play_key = sequencer_view::take_play_key(input);
            }
        }
        for note in self.keyboard.handle(input, typing) {
            match note {
                KeyboardNote::On { note, velocity } => self.engine.control.note_on(note, velocity),
                KeyboardNote::Off { note } => self.engine.control.note_off(note),
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render
            .set_analysis_enabled(self.analysis_viewport.open);
        self.sync_applied_audio();
        self.engine.view.drain_feedback();
        if self.analysis_viewport.open {
            let audio_blocks = self.render.drain_audio_blocks();
            analysis::feed_real_time_audio(&mut self.analysis.lock(), audio_blocks);
        } else {
            drop(self.render.drain_audio_blocks());
        }
        for key in self.engine.view.take_recorded_keys() {
            self.pattern_view
                .record_key(key, &mut self.deck.patch, &self.engine.control);
        }
        self.main_viewport.drive(ctx);

        let mut midi_updates = Vec::new();
        self.engine
            .view
            .drain_midi_ui_updates(|update| midi_updates.push(update));
        for update in midi_updates {
            self.apply_midi_ui_update(update);
        }
        if !self.pattern_view.is_drawing(ctx) {
            self.deck
                .record_labelled(self.pattern_view.take_change().as_deref());
        }
        self.handle_mcp_requests();

        let mut imports = Vec::new();
        self.engine
            .view
            .drain_midi_program_imports(|program| imports.push(program));
        let mut saved_any = false;
        for program in imports {
            let Some(path) = midi::midi_program_import_path(&program) else {
                self.deck.store.last_error = Some(format!(
                    "Could not import bank {} program {}: the library has no place for it",
                    program.bank(),
                    program.program()
                ));
                continue;
            };
            let source = program.source();
            let patch = program.into_stored().into_program();
            match self.deck.store.import(&path, &patch) {
                Ok(written) => {
                    saved_any = true;
                    if self
                        .failed_import
                        .take_if(|(at, _)| *at == path)
                        .is_some_and(|(_, told)| self.deck.store.last_error.as_ref() == Some(&told))
                    {
                        self.deck.store.last_error = None;
                    }
                    eprintln!("Imported {source:?} program to {written}");
                }
                Err(err) => {
                    let library = &self.deck.store.library;
                    let why = library.failure("import", ItemKind::Patch, &path, &err);
                    // A dump brings many, and the bar has room for the last.
                    eprintln!("{why}");
                    self.failed_import = Some((path, why.clone()));
                    self.deck.store.last_error = Some(why);
                }
            }
        }
        if saved_any {
            self.deck.store.refresh();
        }

        self.deck.tick(
            ctx,
            &mut Rev2Player {
                engine: &self.engine.control,
                edit_layer: &mut self.edit_layer,
                muted: self.monitor.synth_muted(),
            },
        );

        if self.last_autosave.elapsed() >= AUTOSAVE_INTERVAL {
            self.persist();
            self.last_autosave = Instant::now();
        }

        self.midi_inputs.tick();
        self.engine.control.midi_output().tick();

        if self.monitor.synth_muted() {
            self.engine.control.mute_all_layers();
        }

        let analysis = self.analysis.clone();
        let filter_type = self.filter_type.clone();
        let analysis_control = self.engine.control.clone();

        self.analysis_viewport.show_deferred(ctx, move |ui| {
            let mut state = analysis.lock();
            let mut selected_filter = filter_type.lock();
            analysis::show(ui, &mut state, &analysis_control, &mut selected_filter);
        });

        let sequencer_active = [LayerId::A, LayerId::B]
            .into_iter()
            .map(|layer| self.engine.view.sequencer_playback_status(layer))
            .any(|status| status.running || status.recording);
        ctx.request_repaint_after(if sequencer_active || self.analysis_viewport.open {
            ACTIVE_REPAINT_INTERVAL
        } else {
            IDLE_REPAINT_INTERVAL
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.text_field_focused {
            let redo = egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            );
            let undo = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
            let forward = ui.input_mut(|input| input.consume_shortcut(&redo));
            if forward || ui.input_mut(|input| input.consume_shortcut(&undo)) {
                let mut player = Rev2Player {
                    engine: &self.engine.control,
                    edit_layer: &mut self.edit_layer,
                    muted: self.monitor.synth_muted(),
                };
                if forward {
                    self.deck.redo(&mut player);
                } else {
                    self.deck.undo(&mut player);
                }
            }
        }
        for key in std::mem::take(&mut self.pattern_keys) {
            let playback = self.engine.view.sequencer_playback_status(self.edit_layer);
            let copied = self.pattern_view.handle_key(
                key,
                &mut self.deck.patch,
                self.edit_layer,
                &self.engine.control,
                playback,
            );
            if let Some(text) = copied {
                ui.ctx().copy_text(text);
            }
        }
        if std::mem::take(&mut self.play_key) {
            let playback = self.engine.view.sequencer_playback_status(self.edit_layer);
            sequencer_view::play_or_stop(
                &self.deck.patch,
                self.edit_layer,
                &self.engine.control,
                playback,
            );
        }

        tab_bar(ui, &mut self.active_tab);

        let active = self.engine.view.active_voices();
        let total = self.engine.view.total_voices();
        let metrics = self.render.metrics();

        status_bar(ui, active, total, metrics);

        egui::CentralPanel::default().show_inside(ui, |ui| match self.active_tab {
            Tab::Parameters => {
                let mut filter_type = self.filter_type.lock();
                let playback_status = self.engine.view.layer_playback_status();
                let sequencer_playback = [
                    self.engine.view.sequencer_playback_status(LayerId::A),
                    self.engine.view.sequencer_playback_status(LayerId::B),
                ];
                params::show(
                    ui,
                    &mut self.params_state,
                    &mut self.deck,
                    &mut self.edit_layer,
                    playback_status,
                    sequencer_playback,
                    &mut self.pattern_view,
                    &self.engine.control,
                    &mut self.analysis_viewport.open,
                    &mut filter_type,
                    self.config.settings.midi.output_port.as_deref(),
                    &mut self.monitor,
                    &mut self.keyboard,
                );
                self.render.set_input_enabled(self.monitor.input_enabled());
            }
            Tab::Sequencer => {
                let status = [
                    self.engine.view.sequencer_playback_status(LayerId::A),
                    self.engine.view.sequencer_playback_status(LayerId::B),
                ];
                let layer_playback = self.engine.view.layer_playback_status();
                sequencer_view::show(
                    ui,
                    &mut self.pattern_view,
                    &mut self.deck.patch,
                    &mut self.edit_layer,
                    &self.engine.control,
                    layer_playback,
                    status,
                    self.monitor.synth_muted(),
                );
            }
            Tab::Settings => {
                let applied = self.audio_manager.applied();
                let filter_type = *self.filter_type.lock();
                let save_now = settings_view::show(
                    ui,
                    &mut self.config.settings,
                    &mut self.desktop,
                    &self.audio_baseline,
                    &applied,
                    &self.audio_manager,
                    filter_type,
                    &self.engine.control,
                    &mut self.midi_inputs,
                    &mut self.mcp,
                );
                if save_now {
                    self.config.save();
                    self.desktop.save();
                }
                if self.desktop.dark_theme != self.theme_dark {
                    self.theme_dark = self.desktop.dark_theme;
                    ui.ctx().set_visuals(if self.desktop.dark_theme {
                        egui::Visuals::dark()
                    } else {
                        egui::Visuals::light()
                    });
                }
            }
        });
        self.text_field_focused = ui.ctx().text_edit_focused();
    }
}

pub(crate) fn tab_bar(ui: &mut egui::Ui, active_tab: &mut Tab) {
    egui::Panel::top("tab_bar").show_inside(ui, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(active_tab, Tab::Parameters, "Parameters");
            ui.selectable_value(active_tab, Tab::Sequencer, "Sequencer");
            ui.selectable_value(active_tab, Tab::Settings, "Settings");
        });
        ui.add_space(4.0);
    });
}

pub(crate) fn status_bar(
    ui: &mut egui::Ui,
    active: usize,
    total: usize,
    metrics: Option<AudioMetrics>,
) {
    egui::Panel::bottom("status_bar").show_inside(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(format!("Voices: {active}/{total}"));
            if let Some(metrics) = metrics {
                ui.separator();
                ui.label(metrics_text(&metrics));
            }
        });
    });
}

fn metrics_text(metrics: &AudioMetrics) -> String {
    format!(
        "cb {:.2}/{:.2}ms  render {:.2}/{:.2}ms  deadline {:.2}ms  over {}/{} of {}",
        metrics.callback_avg_ms,
        metrics.callback_max_ms,
        metrics.render_avg_ms,
        metrics.render_max_ms,
        metrics.deadline_ms,
        metrics.overruns,
        metrics.render_overruns,
        metrics.callbacks,
    )
}

fn restore_oscillator_selection(
    config: &Config,
) -> (SourceEngineKind, BandlimitingMethod, MeasuredBankId) {
    let engine =
        SourceEngineKind::from_id(&config.settings.source_engine_id).unwrap_or_else(|| {
            let fallback = SourceEngineKind::default_engine();
            eprintln!(
                "Unknown or unavailable oscillator engine {:?}; using {}",
                config.settings.source_engine_id,
                fallback.id()
            );
            fallback
        });
    let bank = MeasuredBankId::from_id(&config.settings.measured_bank_id).unwrap_or_else(|| {
        let fallback = MeasuredBankId::ALL[0].1;
        eprintln!(
            "Unknown measured bank {:?}; using {}",
            config.settings.measured_bank_id,
            fallback.id()
        );
        fallback
    });
    let blep_method = config
        .settings
        .blep_method_id
        .as_deref()
        .and_then(BandlimitingMethod::from_id)
        .unwrap_or_else(|| {
            if let Some(id) = config.settings.blep_method_id.as_deref() {
                eprintln!(
                    "Unknown BLEP method {id:?}; using {}",
                    BandlimitingMethod::ALL[0].id()
                );
            }
            BandlimitingMethod::ALL[0]
        });
    (engine, blep_method, bank)
}
