//! The application window.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui;
use parking_lot::Mutex;

use synth_chimera::{ParamId, Patch, PatchFile};
use synth_desktop_core::{
    analysis::{
        real_time::{self, RealTimeState, RealTimeViewConfig},
        vu_meter::{self, VU_WIDTH, VuMeterState},
    },
    computer_keyboard::{ComputerKeyboard, KeyboardNote},
    config::{DesktopSettings, SettingsFile},
    midi::{MidiInputEntry, MidiInputPorts, list_input_ports},
    note_name::NoteNaming,
    viewport::{DeferredViewport, RootViewport},
    widgets::knob,
};

use crate::{
    audio_render::{AudioManager, audio_config},
    config::Config,
    engine::EngineBridge,
    midi::{MidiState, UiUpdate},
    ui::{
        panel,
        settings::{self, Devices},
    },
};

const SAVE_INTERVAL: Duration = Duration::from_secs(30);
const REPAINT_INTERVAL: Duration = Duration::from_millis(16);
const DEFAULT_VOLUME: f32 = 1.0;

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

        let mut app = Self {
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
        app.sync_midi();
        app.send_sound();
        app
    }

    fn sync_midi(&mut self) {
        let midi = &self.midi;
        let changed_channel =
            self.midi_ports
                .sync(&self.midi_inputs, None, Default::default(), |context| {
                    midi.handler(context)
                });
        if changed_channel {
            self.bridge.control.all_notes_off();
        }
    }

    /// Brings a new engine to what the panel shows.
    fn send_sound(&self) {
        for id in ParamId::ALL {
            self.bridge.control.set_param(id, self.patch.param(id));
        }
        self.bridge.control.set_master_volume(self.master_volume);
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
        self.config.computer_keyboard = self.keyboard.enabled;
        self.config.main_viewport = self.main_viewport.geometry();
        self.config.scope_open = self.scope_viewport.open;
        self.config.scope_viewport = self.scope_viewport.geometry();
        self.config.scope = RealTimeViewConfig::from_state(&self.scope.lock());
        self.config.save();
        self.desktop.save();
        self.last_save = Instant::now();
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
            let mut shown = self.devices.is_some();
            if ui.toggle_value(&mut shown, "Audio and MIDI").changed() {
                self.devices = shown.then(Devices::list);
            }
            if ui.button("Default CCs").clicked() {
                self.midi.reset_map();
            }
            if ui.button("All notes off").clicked() {
                self.bridge.control.all_notes_off();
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
            // Notes held on an input that was just dropped would hang.
            self.bridge.control.all_notes_off();
            self.config.midi_inputs = Some(self.midi_inputs.clone());
            self.sync_midi();
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.save();
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let typing = input.viewport_id == egui::ViewportId::ROOT && self.text_field_focused;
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
        self.midi_ports.tick(|context| midi.handler(context));
        for update in self.midi.take_updates() {
            match update {
                UiUpdate::Param(id, value) => self.patch.set_param(id, value),
                UiUpdate::MasterVolume(volume) => self.master_volume = volume,
                UiUpdate::Learnt => self.save(),
            }
        }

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
        egui::Panel::right("meters")
            .exact_size(VU_WIDTH)
            .show_inside(ui, |ui| vu_meter::draw_vu_meter(ui, &mut self.vu));
        egui::CentralPanel::default().show_inside(ui, |ui| {
            self.top_bar(ui);
            self.settings(ui);
            ui.separator();
            panel::show(ui, &mut self.patch, &self.bridge.control, &self.midi);
        });
        self.text_field_focused = ui.ctx().text_edit_focused();
    }
}
