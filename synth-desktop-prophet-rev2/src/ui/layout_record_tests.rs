//! Draws the three tabs without a window and compares what was painted with the
//! records in `layout_records/`, by [`synth_desktop_core::layout_record`].
//!
//! After an intended change, rewrite the records and review their diff:
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p synth-desktop-prophet-rev2 layout_record
//! ```
//!
//! Nothing drawn comes from this machine: the hardware lists, voice metrics and
//! history times are fixed here, and the patch library is a temporary folder.

use std::{fs, net::SocketAddr, path::Path};

use eframe::egui;
use tempfile::TempDir;

use synth_core::{
    MeasuredBankId, VOICE_COUNT,
    dsp::{FilterType, LfoWaveform},
    midi::{MidiChannel, clock::MidiClockMode},
    sequencer::{
        NoteStep, ParamSettings, ParamStep, PatternEdit, PatternPosition, RowKind, RowSettings,
    },
};
use synth_desktop_core::{
    audio::AppliedAudioConfig,
    computer_keyboard::ComputerKeyboard,
    config::DesktopSettings,
    layout_record::{self, Screen},
    library::{LibraryPath, ui::BrowserSettings},
    midi::MidiInputEntry,
    patches::history::Source,
    render::{AudioMetrics, Monitor},
};
use synth_prophet::rev2::{
    EffectType, GlideMode, LayerId, LayerMode, LayerPatch, LayerPlaybackStatus, ModDestination,
    MultiMode, Program, SourceEngineKind,
};

use crate::{
    engine::{
        SequencerPlaybackStatus, SynthEngineAudio, SynthEngineBridge, create_synth_engine_bridge,
    },
    mcp::McpServerManager,
    midi::MidiInputManager,
    patch_format::History,
    patch_player::PatchDeck,
    patch_store,
    render_threads::RenderThreads,
    ui::{
        app::{Tab, status_bar, tab_bar},
        params::{self, ParamsState},
        pattern_view::PatternView,
        sequencer_view,
        settings_view::{self, AudioBaseline, Machine, Settings},
    },
};

/// Tall enough that the Parameters page never scrolls.
const PARAMS_HEIGHT: f32 = 2600.0;
const SEQUENCER_HEIGHT: f32 = 1400.0;
const EFFECTS_HEIGHT: f32 = 600.0;
/// The Settings lists grow with the window, so this one has a usual height.
const SETTINGS_HEIGHT: f32 = 1500.0;
const RECORDS_DIR: &str = "src/ui/layout_records";

#[test]
fn parameters_of_the_default_program_match() {
    check("parameters-default", PARAMS_HEIGHT, |screen| {
        let mut page = ParamsPage::new();
        screen.settle(|ui| page.show(ui));
    });
}

/// Split layers, the hidden kinds of controls, running playback and history.
#[test]
fn parameters_of_a_split_program_match() {
    check("parameters-split", PARAMS_HEIGHT, |screen| {
        let mut page = ParamsPage::new();
        page.split_program();
        screen.settle(|ui| page.show(ui));
    });
}

/// Multi Mode, the whole modulation matrix and the patch browser.
#[test]
fn parameters_with_the_matrix_and_browser_open_match() {
    check("parameters-open", PARAMS_HEIGHT, |screen| {
        let mut page = ParamsPage::new();
        page.engine
            .bridge
            .control
            .set_multi_mode(Some(MultiMode::new(MidiChannel::from_index(2))));
        page.state.source_engine = source_engine("analog-rev2");
        page.filter_type = FilterType::OtaLite;
        page.deck.patch.mode = LayerMode::Stack;
        use_mod_routes(&mut page.deck.patch.layer_a);
        screen.settle(|ui| page.show(ui));
        // The last one is the matrix's; the patch bar has the same mark.
        screen.click("▶", |ui| page.show(ui));
        screen.click("⏷", |ui| page.show(ui));
    });
}

/// One effect of each pair of knob names that the pages above do not draw.
#[test]
fn effects_with_the_other_knobs_match() {
    check("effects", EFFECTS_HEIGHT, |screen| {
        let mut page = EffectsPage::new();
        // The knobs of every effect have the same ids, and this page has five
        // sets of them; egui would paint a warning over them.
        screen
            .ctx
            .options_mut(|options| options.warn_on_id_clash = false);
        screen.settle(|ui| page.show(ui));
    });
}

#[test]
fn sequencer_of_an_empty_pattern_matches() {
    check("sequencer-empty", SEQUENCER_HEIGHT, |screen| {
        let mut page = SequencerPage::new();
        screen.settle(|ui| page.show(ui));
    });
}

#[test]
fn sequencer_of_a_playing_pattern_matches() {
    check("sequencer-playing", SEQUENCER_HEIGHT, |screen| {
        let mut page = SequencerPage::new();
        page.fill_pattern();
        screen.settle(|ui| page.show(ui));
    });
}

#[test]
fn settings_of_a_new_install_match() {
    check("settings-default", SETTINGS_HEIGHT, |screen| {
        let mut page = SettingsPage::new();
        screen.settle(|ui| page.show(ui));
    });
}

#[test]
fn settings_with_devices_chosen_match() {
    check("settings-configured", SETTINGS_HEIGHT, |screen| {
        let mut page = SettingsPage::new();
        page.configure();
        screen.settle(|ui| page.show(ui));
        screen.click("Connect an AI client", |ui| page.show(ui));
    });
}

#[test]
fn settings_with_the_server_running_match() {
    check("settings-serving", SETTINGS_HEIGHT, |screen| {
        let mut page = SettingsPage::new();
        page.serve();
        screen.settle(|ui| page.show(ui));
    });
}

fn check(case: &str, height: f32, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, height, draw);
}

/// The bars of the app around one tab.
fn window(ui: &mut egui::Ui, mut tab: Tab, page: impl FnOnce(&mut egui::Ui)) {
    tab_bar(ui, &mut tab);
    status_bar(ui, 3, VOICE_COUNT, Some(metrics()));
    egui::CentralPanel::default().show_inside(ui, page);
}

/// What every page is drawn against: an engine that nothing renders.
struct Engine {
    /// Held so that the queues to the engine stay open.
    _audio: SynthEngineAudio,
    bridge: SynthEngineBridge,
}

impl Engine {
    fn new() -> Self {
        let (audio, bridge) = create_synth_engine_bridge(VOICE_COUNT);
        Self {
            _audio: audio,
            bridge,
        }
    }
}

struct ParamsPage {
    engine: Engine,
    /// Holds the patch library. Only the patch names are drawn, never its path.
    library: TempDir,
    state: ParamsState,
    deck: PatchDeck,
    edit_layer: LayerId,
    playback: LayerPlaybackStatus,
    sequencer: [SequencerPlaybackStatus; 2],
    pattern_view: PatternView,
    analysis_open: bool,
    filter_type: FilterType,
    output_port: Option<&'static str>,
    monitor: Monitor,
    keyboard: ComputerKeyboard,
}

impl ParamsPage {
    fn new() -> Self {
        let library = tempfile::tempdir().unwrap();
        let mut store = patch_store::open_at(library.path());
        let patch = Program::default();
        for name in ["Bass/Deep", "Pads/Slow", "Lead"] {
            let path = LibraryPath::parse(name).unwrap();
            store.save(&path, &patch).unwrap();
        }
        store.set_loaded_patch("", &patch);
        let deck = PatchDeck::new(store, History::default(), BrowserSettings::default(), patch);
        Self {
            engine: Engine::new(),
            library,
            state: ParamsState::default(),
            deck,
            edit_layer: LayerId::A,
            playback: LayerPlaybackStatus {
                mode: LayerMode::Normal,
                edit_layer: LayerId::A,
                rendered_mask: 0b01,
                degraded: false,
            },
            sequencer: Default::default(),
            pattern_view: PatternView::default(),
            analysis_open: false,
            filter_type: FilterType::OtaCascade,
            output_port: None,
            monitor: Monitor::default(),
            keyboard: ComputerKeyboard::new(false),
        }
    }

    fn split_program(&mut self) {
        self.deck.patch.mode = LayerMode::Split;
        self.deck.patch.set_split_point(52);
        self.edit_layer = LayerId::B;
        self.playback = LayerPlaybackStatus {
            mode: LayerMode::Split,
            edit_layer: LayerId::B,
            rendered_mask: 0b11,
            degraded: true,
        };
        let layer = self.deck.patch.layer_mut(LayerId::B);
        layer.osc1.keyboard_on = false;
        layer.osc2.keyboard_on = false;
        layer.glide_mode = GlideMode::FixedTime;
        layer.lfos[1].destination = ModDestination::ALL[1];
        layer.lfos[1].waveform = LfoWaveform::from_index(3);
        layer.lfos[2].destination = ModDestination::ALL[2];
        layer.lfos[2].clock_sync = true;
        layer.effects.effect_type = EffectType::from_index(1);
        layer.effects.enabled = true;
        layer.arp.enabled = true;
        use_mod_routes(layer);
        self.state.selected_lfo = 2;
        self.state.selected_mod_route = 9;
        self.state.source_engine = source_engine("measured-rev2");
        self.state.measured_bank = MeasuredBankId::ALL[0].1;
        self.state.master_volume = 0.4;
        self.filter_type = FilterType::OtaLite;
        self.output_port = Some("Fixture Out");
        self.monitor = Monitor::Both;
        self.keyboard = ComputerKeyboard::new(true);
        self.analysis_open = true;
        self.sequencer[1] = SequencerPlaybackStatus {
            running: true,
            pattern: None,
            recording: true,
        };
        // Changed since it was loaded, so the name is marked.
        self.deck
            .store
            .set_loaded_patch("Bass/Deep", &Program::default());
        self.deck.history = fixed_history(&self.library, &self.deck.patch);
        self.deck.history_open = true;
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        window(ui, Tab::Parameters, |ui| {
            params::show(
                ui,
                &mut self.state,
                &mut self.deck,
                &mut self.edit_layer,
                self.playback,
                self.sequencer,
                &mut self.pattern_view,
                &self.engine.bridge.control,
                &mut self.analysis_open,
                &mut self.filter_type,
                self.output_port,
                &mut self.monitor,
                &mut self.keyboard,
            )
        });
    }
}

/// Free slot 2 and the third dedicated source, neither of them selected.
fn use_mod_routes(layer: &mut LayerPatch) {
    layer.mod_matrix.free_slots[1].enabled = true;
    layer.mod_matrix.dedicated[2].enabled = true;
}

/// The effects module alone, once for each effect.
struct EffectsPage {
    engine: Engine,
    state: ParamsState,
    layers: [LayerPatch; 5],
}

impl EffectsPage {
    fn new() -> Self {
        let layers = [
            EffectType::Chorus,
            EffectType::Reverb,
            EffectType::RingMod,
            EffectType::Distortion,
            EffectType::HighPassFilter,
        ]
        .map(|effect_type| {
            let mut layer = Program::default().layer_a.clone();
            layer.effects.enabled = true;
            layer.effects.effect_type = effect_type;
            layer.effects.mix = 0.5;
            layer.effects.param1 = 0.3;
            layer.effects.param2 = 0.8;
            layer
        });
        Self {
            engine: Engine::new(),
            state: ParamsState::default(),
            layers,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        window(ui, Tab::Parameters, |ui| {
            for layer in &mut self.layers {
                ui.push_id(layer.effects.effect_type.index(), |ui| {
                    params::effects_module(
                        ui,
                        &mut self.state,
                        layer,
                        &self.engine.bridge.control,
                        true,
                    );
                });
            }
        });
    }
}

struct SequencerPage {
    engine: Engine,
    view: PatternView,
    patch: Program,
    edit_layer: LayerId,
    playback: [SequencerPlaybackStatus; 2],
}

impl SequencerPage {
    fn new() -> Self {
        Self {
            engine: Engine::new(),
            view: PatternView::default(),
            patch: Program::default(),
            edit_layer: LayerId::A,
            playback: Default::default(),
        }
    }

    /// A row of each kind, some steps on, and the pattern playing.
    fn fill_pattern(&mut self) {
        let kinds = [
            RowSettings::default().kind,
            RowKind::Gate,
            RowKind::Param(ParamSettings::default()),
        ];
        let pattern = self.patch.patterns.layer_a.selected_mut();
        for (row, kind) in (0..).zip(kinds) {
            pattern.apply(PatternEdit::InsertRow {
                row,
                settings: RowSettings {
                    kind,
                    ..RowSettings::default()
                },
            });
        }
        for step in [0, 4, 6] {
            let value = NoteStep {
                on: true,
                slide: step == 4,
                ..NoteStep::default()
            };
            pattern.apply(PatternEdit::SetNoteStep {
                row: 0,
                step,
                value,
            });
            pattern.apply(PatternEdit::SetNoteStep {
                row: 1,
                step,
                value,
            });
            pattern.apply(PatternEdit::SetParamStep {
                row: 2,
                step,
                value: ParamStep {
                    on: true,
                    ..ParamStep::default()
                },
            });
        }
        let mut steps = PatternPosition::default().steps;
        steps[..3].fill(Some(4));
        self.playback[0] = SequencerPlaybackStatus {
            running: true,
            pattern: Some(PatternPosition {
                pattern: 0,
                sixteenth: 4,
                steps,
            }),
            recording: false,
        };
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        window(ui, Tab::Sequencer, |ui| {
            sequencer_view::show(
                ui,
                &mut self.view,
                &mut self.patch,
                &mut self.edit_layer,
                &self.engine.bridge.control,
                LayerPlaybackStatus {
                    mode: LayerMode::Normal,
                    edit_layer: LayerId::A,
                    rendered_mask: 0b01,
                    degraded: false,
                },
                self.playback,
                false,
            )
        });
    }
}

struct SettingsPage {
    engine: Engine,
    settings: Settings,
    desktop: DesktopSettings,
    baseline: AudioBaseline,
    midi_inputs: MidiInputManager,
    mcp: McpServerManager,
    machine: Machine,
}

impl SettingsPage {
    fn new() -> Self {
        let engine = Engine::new();
        let control = &engine.bridge.control;
        let midi_inputs = MidiInputManager::new(control.clone(), control.midi_output());
        let settings = Settings::default();
        let desktop = DesktopSettings::default();
        Self {
            baseline: AudioBaseline::from_settings(&desktop, &settings),
            engine,
            settings,
            desktop,
            midi_inputs,
            mcp: McpServerManager::new(),
            machine: Machine {
                midi_inputs: Vec::new(),
                midi_outputs: Vec::new(),
                audio_outputs: Vec::new(),
                audio_inputs: Vec::new(),
                output_channels: None,
                input_channels: None,
                render_threads: [RenderThreads::AUTO]
                    .into_iter()
                    .chain((1..=4).map(RenderThreads::fixed))
                    .collect(),
            },
        }
    }

    /// Devices listed and chosen, one of them unplugged, changes not applied,
    /// and the MCP server enabled and open to the network.
    fn configure(&mut self) {
        self.machine.midi_inputs = vec!["Fixture Keys".into(), "Fixture Pads".into()];
        self.machine.midi_outputs = vec!["Fixture Synth".into()];
        self.machine.audio_outputs = vec!["Fixture Speakers".into()];
        self.machine.audio_inputs = vec!["Fixture Line In".into()];
        self.machine.output_channels = Some(4);
        self.machine.input_channels = Some(2);
        let midi = &mut self.settings.midi;
        midi.inputs = ["Fixture Keys", "Unplugged Controller"]
            .map(|port| MidiInputEntry::new(port.to_owned()))
            .into();
        midi.output_port = Some("Fixture Synth".into());
        midi.clock_mode = MidiClockMode::Slave;
        self.settings.multi_mode_channel = Some(0);
        self.settings.two_pole_self_oscillation = true;
        self.settings.mcp.enabled = true;
        self.settings.mcp.allow_lan = true;
        self.settings.mcp.auth_token = "fixture-token".into();
        self.desktop.audio_device = Some("Fixture Speakers".into());
        self.desktop.audio_input = Some("Unplugged Mixer".into());
        self.desktop.sample_rate = Some(48_000);
    }

    fn serve(&mut self) {
        self.settings.mcp.enabled = true;
        let address = SocketAddr::from(([127, 0, 0, 1], self.settings.mcp.port));
        self.mcp.pretend_running(&self.settings.mcp, address);
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        // The theme box shows the theme that is drawn.
        self.desktop.dark_theme = ui.visuals().dark_mode;
        window(ui, Tab::Settings, |ui| {
            settings_view::page(
                ui,
                &mut self.settings,
                &mut self.desktop,
                &self.baseline,
                &AppliedAudioConfig::default(),
                &|_| {},
                FilterType::OtaCascade,
                &self.engine.bridge.control,
                &mut self.midi_inputs,
                &mut self.mcp,
                &self.machine,
            );
        });
    }
}

/// A history whose entries always read as just made.
fn fixed_history(dir: &TempDir, patch: &Program) -> History {
    let mut history = History::load(dir.path());
    let mut changed = Program::default();
    history.observe_labelled(&changed, "", Source::User, None);
    changed.layer_a.filter.cutoff = 500.0;
    history.observe_labelled(
        &changed,
        "",
        Source::Ai("set_params".into()),
        Some("Darker"),
    );
    history.observe_labelled(patch, "Bass/Deep", Source::User, None);
    history.set_pinned(history.entries()[1].id, true);
    history.save();

    let path = dir.path().join("history.json");
    let mut file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for entry in file["entries"].as_array_mut().unwrap() {
        entry["at"] = u64::MAX.into();
    }
    fs::write(&path, file.to_string()).unwrap();
    History::load(dir.path())
}

fn metrics() -> AudioMetrics {
    AudioMetrics {
        callback_avg_ms: 1.25,
        callback_max_ms: 2.5,
        render_avg_ms: 1.0,
        render_max_ms: 2.0,
        deadline_ms: 5.33,
        overruns: 1,
        render_overruns: 2,
        callbacks: 1000,
    }
}

fn source_engine(id: &str) -> SourceEngineKind {
    SourceEngineKind::from_id(id).expect("built with every oscillator engine")
}
