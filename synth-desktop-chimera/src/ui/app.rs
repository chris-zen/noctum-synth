//! The application window.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui;
use parking_lot::Mutex;

use synth_chimera::{ParamId, Patch, PatchFile};
use synth_core::midi::clock::MidiClockMode;
use synth_desktop_core::{
    analysis::{
        real_time::{self, RealTimeState, RealTimeViewConfig},
        vu_meter::{self, VU_WIDTH, VuMeterState},
    },
    computer_keyboard::{ComputerKeyboard, KeyboardNote},
    config::{DesktopSettings, SettingsFile, instrument_dir},
    midi::{MidiInputEntry, MidiInputPorts, list_input_ports},
    note_name::NoteNaming,
    viewport::{DeferredViewport, RootViewport},
    widgets::knob,
};

use crate::{
    audio_render::{AudioManager, audio_config},
    config::{Config, INSTRUMENT},
    engine::{EngineBridge, EngineControl},
    mcp::{
        McpServerManager,
        dispatch::{McpContext, dispatch},
    },
    midi::{MidiState, UiUpdate},
    patches::Patches,
    ui::{
        browser::{Live, PatchBrowser},
        mcp_settings,
        panel::{self, Clock},
        settings::{self, Devices},
    },
};

const SAVE_INTERVAL: Duration = Duration::from_secs(30);
const REPAINT_INTERVAL: Duration = Duration::from_millis(16);
const DEFAULT_VOLUME: f32 = 1.0;
/// The height the window is given so that the browser fits under the panel.
const BROWSING_HEIGHT: f32 = 700.0;

pub struct App {
    bridge: EngineBridge,
    patch: Patch,
    master_volume: f32,
    midi: MidiState,
    midi_ports: MidiInputPorts,
    midi_inputs: Vec<MidiInputEntry>,
    keyboard: ComputerKeyboard,
    /// Whether a text field of the main window has keyboard focus.
    text_field_focused: bool,
    vu: VuMeterState,
    scope: Arc<Mutex<RealTimeState>>,
    scope_viewport: DeferredViewport,
    main_viewport: RootViewport,
    /// Present while the settings are shown.
    devices: Option<Devices>,
    audio_manager: AudioManager,
    applied_audio_generation: u64,
    sample_rate: f32,
    config: Config,
    desktop: SettingsFile<DesktopSettings>,
    last_save: Instant,
    patches: Patches,
    browser: PatchBrowser,
    mcp: McpServerManager,
    mcp_shown: bool,
    /// Patches saved through MCP since the app started.
    mcp_created: BTreeSet<String>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        bridge: EngineBridge,
        audio_manager: AudioManager,
        midi_port: Option<String>,
        config: Config,
        desktop: SettingsFile<DesktopSettings>,
    ) -> Self {
        cc.egui_ctx.set_visuals(if desktop.dark_theme {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });

        let midi = MidiState::new(bridge.control.clone(), config.cc_map.clone());
        let mut midi_inputs = config.midi_inputs.clone().unwrap_or_else(|| {
            list_input_ports()
                .into_iter()
                .map(MidiInputEntry::new)
                .collect()
        });
        if let Some(port) = midi_port
            && !midi_inputs.iter().any(|entry| entry.port == port)
        {
            midi_inputs.push(MidiInputEntry::new(port));
        }

        let mut scope = RealTimeState::default();
        config.scope.apply_to(&mut scope);

        // Without a config folder the library is beside the app.
        let dir = instrument_dir(INSTRUMENT);
        let mut patches = Patches::open(dir.as_deref().unwrap_or(Path::new("")));
        if dir.is_some()
            && let Err(error) = patches.install_factory()
        {
            eprintln!("Cannot install the factory patches: {error}");
        }
        if let Some(name) = &config.loaded_patch {
            patches.reopen(name);
        }
        let mut mcp = McpServerManager::new();
        if config.mcp.enabled {
            mcp.apply(&config.mcp, &cc.egui_ctx);
        }

        let mut app = Self {
            patches,
            browser: PatchBrowser::new(config.browser.clone()),
            mcp,
            mcp_shown: false,
            mcp_created: BTreeSet::new(),
            patch: config
                .patch
                .clone()
                .and_then(PatchFile::into_patch)
                .unwrap_or_default(),
            master_volume: config.master_volume.unwrap_or(DEFAULT_VOLUME),
            midi,
            midi_ports: MidiInputPorts::new(),
            midi_inputs,
            keyboard: ComputerKeyboard::new(config.computer_keyboard),
            text_field_focused: false,
            vu: VuMeterState::default(),
            scope: Arc::new(Mutex::new(scope)),
            scope_viewport: DeferredViewport::from_config(
                "scope",
                "Scope",
                [700.0, 500.0],
                config.scope_open,
                config.scope_viewport,
            ),
            main_viewport: RootViewport::from_config(config.main_viewport),
            devices: None,
            audio_manager,
            applied_audio_generation: 0,
            sample_rate: 48_000.0,
            bridge,
            config,
            desktop,
            last_save: Instant::now(),
        };
        app.normalize_clock();
        app.sync_midi();
        app.send_sound();
        app
    }

    /// Drops a clock mode the app does not offer, and a clock source that is
    /// not one of the inputs, for the patch's tempo.
    fn normalize_clock(&mut self) {
        let inputs = &self.midi_inputs;
        let source = self.clock_source().map(ToOwned::to_owned);
        self.config.clock_source =
            source.filter(|source| inputs.iter().any(|entry| entry.port == *source));
        self.config.clock_mode = clock_mode(self.config.clock_source.as_deref());
    }

    /// The input whose MIDI clock is followed; `None` for the patch's tempo.
    fn clock_source(&self) -> Option<&str> {
        let source = self.config.clock_source.as_deref();
        source.filter(|_| self.config.clock_mode.receives_clock())
    }

    fn follow_clock(&mut self, source: Option<String>) {
        self.config.clock_mode = clock_mode(source.as_deref());
        self.config.clock_source = source;
        self.sync_midi();
        self.restart_clock();
    }

    /// The engine starts over, so that the tempo of the old source goes.
    fn restart_clock(&self) {
        let control = &self.bridge.control;
        control.set_midi_clock_mode(MidiClockMode::Off);
        control.set_midi_clock_mode(self.config.clock_mode);
    }

    fn sync_midi(&mut self) {
        let midi = &self.midi;
        let changed_channel = self.midi_ports.sync(
            &self.midi_inputs,
            self.config.clock_source.as_deref(),
            self.config.clock_mode,
            |context| midi.handler(context),
        );
        if changed_channel {
            self.bridge.control.let_go();
        }
    }

    /// Brings a new engine to what the panel shows.
    fn send_sound(&self) {
        send_sound(
            &self.bridge.control,
            &self.patch,
            self.master_volume,
            self.config.clock_mode,
        );
    }

    fn sync_applied_audio(&mut self) {
        let applied = self.audio_manager.applied();
        if applied.generation == self.applied_audio_generation {
            return;
        }
        self.applied_audio_generation = applied.generation;
        if applied.sample_rate > 0 {
            self.sample_rate = applied.sample_rate as f32;
            self.scope.lock().sample_rate = self.sample_rate;
        }
        if applied.error.is_none() {
            self.desktop.sample_rate = applied.sample_rate_setting;
            self.send_sound();
        }
    }

    fn save(&mut self) {
        self.config.patch = Some(PatchFile::from(&self.patch));
        self.config.master_volume = Some(self.master_volume);
        self.config.cc_map = self.midi.map();
        self.config.loaded_patch = self.patches.loaded().map(ToString::to_string);
        self.config.browser = self.browser.settings().clone();
        self.config.computer_keyboard = self.keyboard.enabled;
        self.config.main_viewport = self.main_viewport.geometry();
        self.config.scope_open = self.scope_viewport.open;
        self.config.scope_viewport = self.scope_viewport.geometry();
        self.config.scope = RealTimeViewConfig::from_state(&self.scope.lock());
        self.config.save();
        self.desktop.save();
        self.last_save = Instant::now();
    }

    /// The sound, the library and the engine, for what changes all three.
    fn live(&mut self) -> (&mut PatchBrowser, Live<'_>) {
        (
            &mut self.browser,
            Live {
                patch: &mut self.patch,
                patches: &mut self.patches,
                control: &self.bridge.control,
            },
        )
    }

    fn handle_mcp_requests(&mut self) {
        for request in self.mcp.take_requests() {
            let mut ctx = McpContext {
                patch: &mut self.patch,
                patches: &mut self.patches,
                control: &self.bridge.control,
                sample_rate: self.sample_rate as u32,
                allow_overwrite: self.config.mcp.allow_overwrite_patches,
                created: &mut self.mcp_created,
            };
            // A client that gave up no longer listens.
            let _ = request.reply.send(dispatch(&mut ctx, request.op));
        }
    }

    fn patch_bar(&mut self, ui: &mut egui::Ui) {
        let name = match self.patches.loaded() {
            Some(path) if self.patches.is_modified(&self.patch) => format!("{path} *"),
            Some(path) => path.to_string(),
            None => "Unsaved sound".to_owned(),
        };
        ui.horizontal(|ui| {
            let mut open = self.browser.is_open();
            let clicked = ui
                .toggle_value(&mut open, "Patches")
                .on_hover_text("Cmd+O")
                .changed();
            let save = ui.button("Save").clicked();
            let save_as = ui.button("Save as…").clicked();
            ui.strong(name);
            if let Some(error) = &self.browser.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let (browser, mut live) = self.live();
            if clicked {
                browser.toggle(&mut live);
                if browser.is_open() {
                    make_room(ui.ctx());
                }
            }
            if save {
                browser.save(&mut live);
            }
            if save_as {
                browser.open_save_as(live.patches);
            }
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let mut volume = self.master_volume;
            if knob(
                ui,
                "Volume",
                &mut volume,
                0.0..=1.0,
                DEFAULT_VOLUME,
                0.0,
                egui::Id::new("master_volume"),
            ) {
                self.master_volume = volume;
                self.bridge.control.set_master_volume(volume);
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.keyboard.enabled, "Computer keyboard");
            if self.keyboard.enabled {
                let octave_note = u8::try_from(
                    (i32::from(self.keyboard.octave) - NoteNaming::Keyboard.first_octave()) * 12,
                )
                .unwrap_or(0);
                ui.weak(format!(
                    "A = {} (Z/X octave, C/V velocity {})",
                    NoteNaming::Keyboard.name(i32::from(octave_note)),
                    self.keyboard.velocity_step
                ));
            }
            ui.separator();
            ui.toggle_value(&mut self.scope_viewport.open, "Scope");
            ui.toggle_value(&mut self.mcp_shown, "MCP");
            let mut shown = self.devices.is_some();
            if ui.toggle_value(&mut shown, "Audio and MIDI").changed() {
                self.devices = shown.then(Devices::list);
            }
            if ui.button("Default CCs").clicked() {
                self.midi.reset_map();
            }
            if ui
                .button("All notes off")
                .on_hover_text(
                    "Silences notes, echoes and reverb, lifts the pedal and lets go of the \
                     wheels and aftertouch",
                )
                .clicked()
            {
                self.bridge.control.panic();
            }
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let Some(devices) = &mut self.devices else {
            return;
        };
        if settings::audio_settings(ui, &mut self.desktop, devices) {
            self.audio_manager.apply(audio_config(&self.desktop));
        }
        let changed = settings::midi_settings(ui, &mut self.midi_inputs, devices, |port| {
            self.midi_ports.connection_state(port)
        });
        if changed {
            self.config.midi_inputs = Some(self.midi_inputs.clone());
            let mode = self.config.clock_mode;
            self.normalize_clock();
            self.sync_midi();
            if mode != self.config.clock_mode {
                self.restart_clock();
            }
            // What an input that was just dropped held would hang.
            self.bridge.control.let_go();
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.save();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let typing = input.viewport_id == egui::ViewportId::ROOT && self.text_field_focused;
        if input.viewport_id == egui::ViewportId::ROOT {
            self.browser.take_keys(ctx, input, self.text_field_focused);
        }
        for note in self.keyboard.handle(input, typing) {
            match note {
                KeyboardNote::On { note, velocity } => self.bridge.control.note_on(note, velocity),
                KeyboardNote::Off { note } => self.bridge.control.note_off(note),
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_applied_audio();
        self.main_viewport.drive(ctx);
        let midi = &self.midi;
        if self.midi_ports.tick(|context| midi.handler(context)) {
            self.bridge.control.let_go();
        }
        for update in self.midi.take_updates() {
            match update {
                UiUpdate::Param(id, value) => self.patch.set_param(id, value),
                UiUpdate::MasterVolume(volume) => self.master_volume = volume,
                UiUpdate::Learnt => self.save(),
            }
        }

        self.handle_mcp_requests();
        self.browser.tick(&self.patch, &self.bridge.control);

        let mut blocks = std::collections::VecDeque::new();
        self.bridge.drain_audio_blocks(|block| {
            self.vu.feed(&block, self.sample_rate);
            blocks.push_back(block);
        });
        if self.scope_viewport.open {
            real_time::feed_audio(&mut self.scope.lock(), blocks);
        }
        let scope = self.scope.clone();
        self.scope_viewport.show_deferred(ctx, move |ui| {
            real_time::show(ui, &mut scope.lock());
        });

        if self.last_save.elapsed() >= SAVE_INTERVAL {
            self.save();
        }
        ctx.request_repaint_after(REPAINT_INTERVAL);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::bottom("status_bar").show_inside(ui, |ui| {
            let applied = self.audio_manager.applied();
            match &applied.error {
                Some(error) => ui.colored_label(ui.visuals().error_fg_color, error),
                None => ui.label(format!(
                    "{} Hz, {} late callbacks",
                    applied.sample_rate,
                    self.bridge.overruns()
                )),
            };
        });
        let (browser, mut live) = self.live();
        if browser.apply_shortcut(&mut live) {
            make_room(ui.ctx());
        }
        browser.show_panel(ui, &mut live);
        egui::Panel::right("meters")
            .exact_size(VU_WIDTH)
            .show_inside(ui, |ui| vu_meter::draw_vu_meter(ui, &mut self.vu));
        egui::CentralPanel::default().show_inside(ui, |ui| {
            // The modulation and the settings need more than a small window has.
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    self.patch_bar(ui);
                    self.top_bar(ui);
                    self.settings(ui);
                    if self.mcp_shown && mcp_settings::show(ui, &mut self.config.mcp, &mut self.mcp)
                    {
                        self.save();
                    }
                    ui.separator();
                    let source = self.clock_source().map(ToOwned::to_owned);
                    let mut clock = Clock {
                        followed_bpm: source.is_some().then(|| self.bridge.tempo_bpm()),
                        source: source.clone(),
                        inputs: &self.midi_inputs,
                    };
                    let opened = panel::show(
                        ui,
                        &mut self.patch,
                        &self.bridge.control,
                        &self.midi,
                        &mut clock,
                    );
                    let chosen = clock.source;
                    if opened {
                        make_room(ui.ctx());
                    }
                    if chosen != source {
                        self.follow_clock(chosen);
                    }
                });
        });
        let (browser, mut live) = self.live();
        browser.show_dialogs(ui.ctx(), &mut live);
        self.text_field_focused = ui.ctx().text_edit_focused();
    }
}

/// Sends all that a new engine needs to know.
fn send_sound(control: &EngineControl, patch: &Patch, volume: f32, clock_mode: MidiClockMode) {
    for id in ParamId::ALL {
        control.set_param(id, patch.param(id));
    }
    control.set_master_volume(volume);
    control.set_midi_clock_mode(clock_mode);
}

/// Follows `source` if there is one.
fn clock_mode(source: Option<&str>) -> MidiClockMode {
    if source.is_some() {
        MidiClockMode::Slave
    } else {
        MidiClockMode::Off
    }
}

fn make_room(ctx: &egui::Context) {
    let size = ctx.content_rect().size();
    if size.y < BROWSING_HEIGHT {
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            size.x,
            BROWSING_HEIGHT,
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::create_engine_bridge;

    #[test]
    fn a_new_engine_gets_the_sound_the_volume_and_the_clock_mode() {
        let (mut audio, bridge) = create_engine_bridge();
        let mut patch = Patch::default();
        patch.set_param(ParamId::ArpEnabled, 1.0);
        send_sound(&bridge.control, &patch, 0.0, MidiClockMode::Slave);

        let memory = vec![0.0; synth_chimera::delay_memory_len(48_000.0)];
        let mut engine = synth_chimera::SynthEngine::new(48_000.0, memory).unwrap();
        while let Ok(message) = audio.control.pop() {
            engine.handle_control(message);
        }
        assert_eq!(engine.patch(), &patch);
        // Only a followed clock keeps the patch's tempo from taking over.
        engine.handle_control(synth_core::ControlMessage::MidiRealtime(
            synth_core::midi::clock::MidiRealtimeEvent::TimingClock {
                timestamp_micros: 0,
            },
        ));
        for tick in 1..48 {
            engine.handle_control(synth_core::ControlMessage::MidiRealtime(
                synth_core::midi::clock::MidiRealtimeEvent::TimingClock {
                    timestamp_micros: tick * 25_000,
                },
            ));
        }
        assert!((engine.tempo_bpm() - 100.0).abs() < 0.1);
        // At no volume the arpeggio is silent.
        engine.note_on(48, 1.0);
        let mut output = [1.0; 4_096];
        engine.process_interleaved(&mut output, 1);
        engine.process_interleaved(&mut output, 1);
        assert!(output.iter().all(|sample| sample.abs() < 1e-3));
    }
}
