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
use synth_prophet::rev2::{
    LayerId, LayerTarget, Patch, SequenceUpdate, SequencerFeedback, SequencerType, SourceEngineKind,
};

use synth_desktop_core::{
    computer_keyboard::{ComputerKeyboard, KeyboardNote},
    config::{DesktopSettings, SettingsFile},
    midi::MidiInputEntry,
    viewport::{DeferredViewport, RootViewport},
};

use crate::{
    audio_render::AudioManager,
    config::Config,
    engine::{AudioMetrics, MidiUiUpdate, SynthEngineBridge},
    history::{History, Source},
    mcp::{
        McpServerManager,
        bridge::McpRequest,
        buffers::Buffers,
        dispatch::{self, McpContext},
    },
    midi::{self, MidiInputManager},
    patch_store::PatchManager,
    ui::{
        analysis::{self, AnalysisState, config::AnalysisConfig},
        params::{self, LivePatch, Monitor, ParamsState, PatchBrowser},
        sequencer_view::{self, SequencerKey, SequencerViewState},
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
    pub active_tab: Tab,
    pub theme_dark: bool,
    pub analysis: Arc<Mutex<AnalysisState>>,
    pub analysis_viewport: DeferredViewport,
    pub main_viewport: RootViewport,
    pub params_state: ParamsState,
    pub sequencer_state: SequencerViewState,
    /// Sequencer keys taken from this frame's input.
    sequencer_keys: Vec<SequencerKey>,
    pub patch: Patch,
    pub edit_layer: LayerId,
    pub midi_inputs: MidiInputManager,
    pub patch_mgr: PatchManager,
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
    /// What the program went through, for going back.
    pub history: History,
    pub history_open: bool,
    patch_browser: PatchBrowser,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        engine: SynthEngineBridge,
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
        engine
            .control
            .set_input_enabled(config.monitor.input_enabled());
        engine.control.set_analysis_enabled(config.analysis_open);

        let mut analysis = AnalysisState::default();
        config.analysis.apply_to(&mut analysis);
        let applied = audio_manager.applied();
        if applied.sample_rate > 0 {
            analysis.real_time.sample_rate = applied.sample_rate as f32;
        }

        let mut patch_mgr = PatchManager::new();
        let mut params_state = ParamsState::default();
        let (source_engine, blep_method, measured_bank) = restore_oscillator_selection(&config);
        params_state.source_engine = source_engine;
        params_state.blep_method = blep_method;
        params_state.measured_bank = measured_bank;
        let mut patch = Patch::default();
        if let Some((restored, loaded_name, baseline)) = patch_mgr.load_autosave() {
            patch_mgr.restore_autosave_metadata(&loaded_name, baseline);
            patch = restored;
        }
        let monitor = config.monitor;
        let keyboard = ComputerKeyboard::new(config.computer_keyboard);
        engine
            .control
            .load_program_respecting_mute(&patch, monitor.synth_muted());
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

        let patch_browser = PatchBrowser::new(config.browser.clone());

        Self {
            engine,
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
            sequencer_state: SequencerViewState::default(),
            sequencer_keys: Vec::new(),
            patch,
            edit_layer: LayerId::A,
            patch_mgr,
            filter_type,
            midi_inputs,
            config,
            desktop,
            audio_manager,
            audio_baseline,
            applied_audio_generation,
            last_autosave: Instant::now(),
            monitor,
            keyboard,
            text_field_focused: false,
            mcp,
            mcp_created_patches: BTreeSet::new(),
            mcp_buffers: Buffers::default(),
            history: History::load(&crate::config::app_dir().unwrap_or_default()),
            history_open: false,
            patch_browser,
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
            patch: &mut self.patch,
            edit_layer: &mut self.edit_layer,
            patch_mgr: &mut self.patch_mgr,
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
            self.history.observe_labelled(
                ctx.patch,
                &ctx.patch_mgr.loaded_name,
                Source::Ai(tool.to_owned()),
                label.as_deref(),
            );
        }
        self.patch_browser.library_changed(&library_changes);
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
                &self.patch,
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
        self.config.browser = self.patch_browser.settings().clone();
        self.config.settings.source_engine_id = self.params_state.source_engine.id().to_owned();
        self.config.settings.measured_bank_id = self.params_state.measured_bank.id().to_owned();
        self.config.settings.blep_method_id = Some(self.params_state.blep_method.id().to_owned());
        self.config.save();
        self.desktop.save();
        self.patch_mgr.save_program_autosave(&self.patch);
        self.history.save();
    }

    fn apply_midi_ui_update(&mut self, update: MidiUiUpdate) {
        match update {
            MidiUiUpdate::Program(program) => {
                self.patch = *program;
                self.edit_layer = LayerId::A;
            }
            MidiUiUpdate::EditLayer(layer) => self.select_edit_layer(layer),
            MidiUiUpdate::LayerMode(mode) => self.patch.mode = mode,
            MidiUiUpdate::SplitPoint(split_point) => self.patch.set_split_point(split_point),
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
                self.patch.layer_mut(layer).set_param(param, value);
            }
            MidiUiUpdate::Modulation {
                target,
                route,
                parameter,
            } => {
                let Some(layer) = LayerId::from_target(target, self.edit_layer) else {
                    return;
                };
                self.patch
                    .layer_mut(layer)
                    .set_modulation_param(route, parameter);
            }
            MidiUiUpdate::Sequence { target, update } => {
                let Some(layer) = LayerId::from_target(target, self.edit_layer) else {
                    return;
                };
                self.patch.layer_mut(layer).sequence.apply(update);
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
        self.patch_browser.keep(&mut self.history);
        self.history.settle();
        self.history
            .observe(&self.patch, &self.patch_mgr.loaded_name, Source::User);
        self.engine.control.midi_output().release_notes();
        self.persist();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let main_window = input.viewport_id == egui::ViewportId::ROOT;
        let typing =
            main_window && (self.text_field_focused || self.sequencer_state.editing_cell());
        // The patch browser is on the Parameters tab, and takes the arrows first.
        if main_window && self.active_tab == Tab::Parameters {
            self.patch_browser
                .take_keys(ctx, input, self.text_field_focused);
        }
        if main_window && !typing {
            // The gated sequencer has no transport.
            let space = self.patch.layer(self.edit_layer).sequence.sequencer_type
                == SequencerType::Polyphonic;
            let arrows = self.active_tab != Tab::Settings;
            // Only where the grid shows what Backspace erases.
            let backspace = self.active_tab == Tab::Sequencer;
            self.sequencer_keys =
                sequencer_view::take_sequencer_keys(input, space, arrows, backspace);
        }
        for note in self.keyboard.handle(input, typing) {
            match note {
                KeyboardNote::On { note, velocity } => self.engine.control.note_on(note, velocity),
                KeyboardNote::Off { note } => self.engine.control.note_off(note),
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.engine
            .control
            .set_analysis_enabled(self.analysis_viewport.open);
        self.sync_applied_audio();
        self.engine.view.drain_feedback();
        if self.analysis_viewport.open {
            let audio_blocks = self.engine.view.drain_audio_blocks();
            analysis::feed_real_time_audio(&mut self.analysis.lock(), audio_blocks);
        } else {
            drop(self.engine.view.drain_audio_blocks());
        }
        let mut sequencer_feedback = Vec::new();
        self.engine
            .view
            .drain_sequencer_feedback(|feedback| sequencer_feedback.push(feedback));
        for feedback in sequencer_feedback {
            self.sequencer_state.apply_feedback(feedback);
            match feedback {
                SequencerFeedback::StepChanged { layer, step, value } => {
                    self.patch.layer_mut(layer).sequence.poly.steps[usize::from(step)] = value;
                    for (lane, value) in value.lanes.into_iter().enumerate() {
                        self.engine.control.midi_output().cache_sequence(
                            LayerTarget::Explicit(layer.into()),
                            SequenceUpdate::PolyLaneStep {
                                step,
                                lane: lane as u8,
                                value,
                            },
                        );
                    }
                }
                SequencerFeedback::RecordOverflow { layer, cursor } => {
                    eprintln!("Layer {layer:?} sequencer record overflow at step {cursor}");
                }
                SequencerFeedback::RecordStatus { .. } => {}
            }
        }
        self.main_viewport.drive(ctx);

        let mut midi_updates = Vec::new();
        self.engine
            .view
            .drain_midi_ui_updates(|update| midi_updates.push(update));
        for update in midi_updates {
            self.apply_midi_ui_update(update);
        }
        self.history
            .observe(&self.patch, &self.patch_mgr.loaded_name, Source::User);
        self.handle_mcp_requests();

        let mut imports = Vec::new();
        self.engine
            .view
            .drain_midi_program_imports(|program| imports.push(program));
        let mut saved_any = false;
        for program in imports {
            let Some(path) = midi::midi_program_import_path(&program) else {
                eprintln!(
                    "Failed to import bank {} program {}: unsupported library slot",
                    program.bank(),
                    program.program()
                );
                continue;
            };
            match self.patch_mgr.import(&path, program.patch()) {
                Ok(written) => {
                    saved_any = true;
                    eprintln!("Imported {:?} program to {written}", program.source());
                }
                Err(err) => eprintln!(
                    "Failed to import bank {} program {}: {err}",
                    program.bank(),
                    program.program()
                ),
            }
        }
        if saved_any {
            self.patch_mgr.refresh();
        }

        self.patch_browser.tick(
            ctx,
            &mut LivePatch {
                patch: &mut self.patch,
                edit_layer: &mut self.edit_layer,
                patch_mgr: &mut self.patch_mgr,
                engine: &self.engine.control,
                history: &mut self.history,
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
            .any(|status| status.running || status.active_step.is_some());
        ctx.request_repaint_after(if sequencer_active || self.analysis_viewport.open {
            ACTIVE_REPAINT_INTERVAL
        } else {
            IDLE_REPAINT_INTERVAL
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.text_field_focused && !self.sequencer_state.editing_cell() {
            let redo = egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            );
            let undo = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
            let forward = ui.input_mut(|input| input.consume_shortcut(&redo));
            if forward || ui.input_mut(|input| input.consume_shortcut(&undo)) {
                params::history_step(
                    &mut self.history,
                    forward,
                    &mut self.patch,
                    &mut self.patch_mgr,
                    self.edit_layer,
                    &self.engine.control,
                    self.monitor.synth_muted(),
                );
            }
        }
        self.sequencer_state
            .finish_cell_edit(ui.ctx(), &mut self.patch, &self.engine.control);
        for key in std::mem::take(&mut self.sequencer_keys) {
            let playback = self.engine.view.sequencer_playback_status(self.edit_layer);
            self.sequencer_state.handle_key(
                key,
                &mut self.patch,
                self.edit_layer,
                &self.engine.control,
                playback,
            );
        }

        egui::Panel::top("tab_bar").show_inside(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.active_tab, Tab::Parameters, "Parameters");
                ui.selectable_value(&mut self.active_tab, Tab::Sequencer, "Sequencer");
                ui.selectable_value(&mut self.active_tab, Tab::Settings, "Settings");
            });
            ui.add_space(4.0);
        });

        let active = self.engine.view.active_voices();
        let total = self.engine.view.total_voices();
        let metrics = self.engine.view.metrics();

        egui::Panel::bottom("status_bar").show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Voices: {active}/{total}"));
                if let Some(metrics) = metrics {
                    ui.separator();
                    ui.label(metrics_text(&metrics));
                }
            });
        });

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
                    &mut self.patch,
                    &mut self.edit_layer,
                    playback_status,
                    sequencer_playback,
                    &mut self.sequencer_state,
                    &self.engine.control,
                    &mut self.analysis_viewport.open,
                    &mut self.patch_mgr,
                    &mut filter_type,
                    self.config.settings.midi.output_port.as_deref(),
                    &mut self.monitor,
                    &mut self.keyboard,
                    &mut self.history,
                    &mut self.history_open,
                    &mut self.patch_browser,
                );
            }
            Tab::Sequencer => {
                let status = [
                    self.engine.view.sequencer_playback_status(LayerId::A),
                    self.engine.view.sequencer_playback_status(LayerId::B),
                ];
                let layer_playback = self.engine.view.layer_playback_status();
                sequencer_view::show(
                    ui,
                    &mut self.sequencer_state,
                    &mut self.patch,
                    &mut self.edit_layer,
                    &self.engine.control,
                    layer_playback,
                    status,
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
