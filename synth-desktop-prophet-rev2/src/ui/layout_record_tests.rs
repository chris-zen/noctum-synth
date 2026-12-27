//! Draws the pages of the three tabs without a window and compares what was painted with the
//! records in `layout_records/`, by [`synth_desktop_core::layout_record`].
//!
//! After an intended change, rewrite the records and review their diff:
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p synth-desktop-prophet-rev2 layout_record
//! ```
//!
//! Nothing drawn comes from this machine: the hardware lists and history times
//! are fixed here, and the patch library is a temporary folder.

use std::{fs, path::Path};

use eframe::egui;
use tempfile::TempDir;

use synth_core::{
    MeasuredBankId, VOICE_COUNT,
    dsp::{FilterType, LfoWaveform},
    midi::MidiChannel,
    sequencer::{
        NoteStep, ParamSettings, ParamStep, PatternEdit, PatternPosition, RowKind, RowSettings,
    },
};
use synth_desktop_core::{
    layout_record::{self, Screen},
    library::{LibraryPath, ui::BrowserSettings},
    patches::history::Source,
    sequencer::PatternView,
};
use synth_prophet::rev2::{
    EffectType, GlideMode, LayerId, LayerMode, LayerPatch, LayerPlaybackStatus, ModDestination,
    MultiMode, ParamId, Program, SourceEngineKind,
};

use crate::{
    engine::{
        SequencerPlaybackStatus, SynthEngineAudio, SynthEngineBridge, create_synth_engine_bridge,
    },
    patch_format::History,
    patch_player::PatchDeck,
    patch_store,
    render_threads::RenderThreads,
    ui::{
        params::{self, ParamsState},
        sequencer,
        settings_view::{self, Settings},
    },
};

/// Heights of the pages, without the bars of the app around them. This one is
/// tall enough that the Sound page never scrolls.
const PARAMS_HEIGHT: f32 = 2511.0;
const SEQUENCER_HEIGHT: f32 = 1345.0;
const EFFECTS_HEIGHT: f32 = 545.0;
const SETTINGS_HEIGHT: f32 = 340.0;
/// The lists grow with the window, so this is what one of a usual height gives.
const SETTINGS_LIST_HEIGHT: f32 = 190.0;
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

/// Every parameter is moved away from the init patch, then every knob is double
/// clicked: what that changes must be back at the init patch.
#[test]
fn a_double_click_on_any_knob_brings_its_init_value() {
    let init = values(&Program::default().layer_a);
    let synced = |layer: &mut LayerPatch| layer.lfos[0].clock_sync = true;
    let unsynced = |_: &mut LayerPatch| {};
    let mut reset = 0;
    for setup in [unsynced as fn(&mut LayerPatch), synced] {
        let mut page = ParamsPage::new();
        let layer = &mut page.deck.patch.layer_a;
        for &(id, value) in &init {
            // To the far end of its range.
            let spec = id.spec();
            let low = value - spec.min > spec.max - value;
            layer.set_param(id, if low { spec.min } else { spec.max });
        }
        layer.effects.effect_type = EffectType::DelayMono;
        setup(layer);
        let mut screen = Screen::new(egui::vec2(1300.0, PARAMS_HEIGHT), true);
        screen.settle(|ui| page.show(ui));
        let moved = page.deck.patch.layer_a.clone();
        let knobs = screen.knobs().to_vec();
        for knob in knobs {
            // Again for each, as two knobs may turn the same parameter.
            page.deck.patch.layer_a = moved.clone();
            let before = values(&moved);
            screen.double_click(knob, |ui| page.show(ui));
            let after = values(&page.deck.patch.layer_a);
            let changed: Vec<_> = (0..after.len())
                .filter(|&index| before[index] != after[index])
                .collect();
            assert!(!changed.is_empty(), "the knob at {knob} did not reset");
            for index in changed {
                let ((id, got), (_, wanted)) = (after[index], init[index]);
                assert!((got - wanted).abs() < 1e-3, "{id:?}: {got}, not {wanted}");
                reset += 1;
            }
        }
    }
    assert!(reset > 60, "{reset}");
}

fn values(layer: &LayerPatch) -> Vec<(ParamId, f32)> {
    let mut values = Vec::new();
    layer.for_each_param(|id, value| values.push((id, value)));
    values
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
fn settings_that_were_changed_match() {
    check("settings-configured", SETTINGS_HEIGHT, |screen| {
        let mut page = SettingsPage::new();
        page.settings.multi_mode_channel = Some(0);
        page.settings.two_pole_self_oscillation = true;
        screen.settle(|ui| page.show(ui));
    });
}

fn check(case: &str, height: f32, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, height, draw);
}

/// The panel that the app gives a page, without its bars.
fn panel(ui: &mut egui::Ui, page: impl FnOnce(&mut egui::Ui)) {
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
    filter_type: FilterType,
    output_port: Option<&'static str>,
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
            filter_type: FilterType::OtaCascade,
            output_port: None,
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
        self.filter_type = FilterType::OtaLite;
        self.output_port = Some("Fixture Out");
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
        panel(ui, |ui| {
            params::show(
                ui,
                &mut self.state,
                &mut self.deck,
                &mut self.edit_layer,
                self.playback,
                self.sequencer,
                &mut self.pattern_view,
                &self.engine.bridge.control,
                &mut self.filter_type,
                self.output_port,
                false,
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
        panel(ui, |ui| {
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
        panel(ui, |ui| {
            sequencer::show(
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
}

impl SettingsPage {
    fn new() -> Self {
        Self {
            engine: Engine::new(),
            settings: Settings::default(),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let render_threads: Vec<_> = std::iter::once(RenderThreads::AUTO)
            .chain((1..=4).map(RenderThreads::fixed))
            .collect();
        panel(ui, |ui| {
            settings_view::show(
                ui,
                &mut self.settings,
                FilterType::OtaCascade,
                &self.engine.bridge.control,
                &render_threads,
                SETTINGS_LIST_HEIGHT,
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

fn source_engine(id: &str) -> SourceEngineKind {
    SourceEngineKind::from_id(id).expect("built with every oscillator engine")
}
