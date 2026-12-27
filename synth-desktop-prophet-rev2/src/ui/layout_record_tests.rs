//! Draws the three tabs without a window and compares what was painted with the
//! records in `layout_records/`: every text with its rectangle and colour, and
//! every frame, knob and mark. A change of layout or colour fails here.
//!
//! After an intended change, rewrite the records and review their diff:
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p synth-desktop-prophet-rev2 layout_record
//! ```
//!
//! Nothing drawn comes from this machine: the hardware lists, voice metrics and
//! history times are fixed here, and the patch library is a temporary folder.

use std::{fmt::Write as _, fs, net::SocketAddr, path::PathBuf};

use eframe::egui::{
    self, Color32, Rect, Shape,
    epaint::{ColorMode, PathStroke},
};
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
    audio::AppliedAudioConfig, computer_keyboard::ComputerKeyboard, config::DesktopSettings,
    library::LibraryPath, midi::MidiInputEntry, patches::history::Source,
};
use synth_prophet::rev2::{
    EffectType, GlideMode, LayerId, LayerMode, LayerPatch, LayerPlaybackStatus, ModDestination,
    MultiMode, Program, SourceEngineKind,
};

use crate::{
    engine::{
        AudioMetrics, SequencerPlaybackStatus, SynthEngineAudio, SynthEngineBridge,
        create_synth_engine_bridge,
    },
    mcp::McpServerManager,
    midi::MidiInputManager,
    patch_format::History,
    patch_store::{self, PatchManager},
    render_threads::RenderThreads,
    ui::{
        app::{Tab, status_bar, tab_bar},
        params::{self, Monitor, ParamsState, PatchBrowser},
        pattern_view::PatternView,
        sequencer_view,
        settings_view::{self, AudioBaseline, Machine, Settings},
    },
};

const WIDTHS: [f32; 2] = [900.0, 1300.0];
/// Tall enough that the Parameters page never scrolls.
const PARAMS_HEIGHT: f32 = 2600.0;
const SEQUENCER_HEIGHT: f32 = 1400.0;
const EFFECTS_HEIGHT: f32 = 600.0;
/// The Settings lists grow with the window, so this one has a usual height.
const SETTINGS_HEIGHT: f32 = 1500.0;
/// Frames for row heights and animations to settle.
const SETTLE_FRAMES: usize = 4;
const UPDATE_VARIABLE: &str = "UPDATE_LAYOUT_RECORDS";
const RECORDS_DIR: &str = "src/ui/layout_records";
const SHOWN_DIFFERENCES: usize = 8;

#[test]
fn parameters_of_the_default_program_match() {
    check(
        "parameters-default",
        Tab::Parameters,
        PARAMS_HEIGHT,
        |screen| {
            let mut page = ParamsPage::new();
            screen.settle(|ui| page.show(ui));
        },
    );
}

/// Split layers, the hidden kinds of controls, running playback and history.
#[test]
fn parameters_of_a_split_program_match() {
    check(
        "parameters-split",
        Tab::Parameters,
        PARAMS_HEIGHT,
        |screen| {
            let mut page = ParamsPage::new();
            page.split_program();
            screen.settle(|ui| page.show(ui));
        },
    );
}

/// Multi Mode, the whole modulation matrix and the patch browser.
#[test]
fn parameters_with_the_matrix_and_browser_open_match() {
    check(
        "parameters-open",
        Tab::Parameters,
        PARAMS_HEIGHT,
        |screen| {
            let mut page = ParamsPage::new();
            page.engine
                .bridge
                .control
                .set_multi_mode(Some(MultiMode::new(MidiChannel::from_index(2))));
            page.state.source_engine = source_engine("analog-rev2");
            page.filter_type = FilterType::OtaLite;
            page.patch.mode = LayerMode::Stack;
            use_mod_routes(&mut page.patch.layer_a);
            screen.settle(|ui| page.show(ui));
            // The last one is the matrix's; the patch bar has the same mark.
            screen.click("▶", |ui| page.show(ui));
            screen.click("⏷", |ui| page.show(ui));
        },
    );
}

/// One effect of each pair of knob names that the pages above do not draw.
#[test]
fn effects_with_the_other_knobs_match() {
    check("effects", Tab::Parameters, EFFECTS_HEIGHT, |screen| {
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
    check(
        "sequencer-empty",
        Tab::Sequencer,
        SEQUENCER_HEIGHT,
        |screen| {
            let mut page = SequencerPage::new();
            screen.settle(|ui| page.show(ui));
        },
    );
}

#[test]
fn sequencer_of_a_playing_pattern_matches() {
    check(
        "sequencer-playing",
        Tab::Sequencer,
        SEQUENCER_HEIGHT,
        |screen| {
            let mut page = SequencerPage::new();
            page.fill_pattern();
            screen.settle(|ui| page.show(ui));
        },
    );
}

#[test]
fn settings_of_a_new_install_match() {
    check(
        "settings-default",
        Tab::Settings,
        SETTINGS_HEIGHT,
        |screen| {
            let mut page = SettingsPage::new();
            screen.settle(|ui| page.show(ui));
        },
    );
}

#[test]
fn settings_with_devices_chosen_match() {
    check(
        "settings-configured",
        Tab::Settings,
        SETTINGS_HEIGHT,
        |screen| {
            let mut page = SettingsPage::new();
            page.configure();
            screen.settle(|ui| page.show(ui));
            screen.click("Connect an AI client", |ui| page.show(ui));
        },
    );
}

#[test]
fn settings_with_the_server_running_match() {
    check(
        "settings-serving",
        Tab::Settings,
        SETTINGS_HEIGHT,
        |screen| {
            let mut page = SettingsPage::new();
            page.serve();
            screen.settle(|ui| page.show(ui));
        },
    );
}

/// Draws a case at every width and theme and compares each with its record.
fn check(case: &str, tab: Tab, height: f32, draw: impl Fn(&mut Screen)) {
    let mut failures = String::new();
    for width in WIDTHS {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut screen = Screen::new(egui::vec2(width, height), dark, tab);
            draw(&mut screen);
            let name = format!("{case}-{width}-{theme}.txt");
            if let Err(difference) = compare(&name, &screen.record) {
                let _ = writeln!(failures, "{difference}");
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{failures}\nIf the change is intended, run with {UPDATE_VARIABLE}=1 and review the diff."
    );
}

fn compare(name: &str, drawn: &str) -> Result<(), String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    let path = dir.join(name);
    if std::env::var_os(UPDATE_VARIABLE).is_some() {
        fs::create_dir_all(&dir).unwrap();
        fs::write(path, drawn).unwrap();
        return Ok(());
    }
    let recorded = fs::read_to_string(&path).map_err(|err| format!("{name}: {err}"))?;
    if recorded == drawn {
        return Ok(());
    }
    let (old, new): (Vec<_>, Vec<_>) = (recorded.lines().collect(), drawn.lines().collect());
    let mut message = format!("{name}: {} lines recorded, {} drawn", old.len(), new.len());
    let differing = (0..old.len().max(new.len())).filter(|&line| old.get(line) != new.get(line));
    for line in differing.take(SHOWN_DIFFERENCES) {
        let shown = |lines: &[&str]| lines.get(line).copied().unwrap_or("(nothing)").to_owned();
        let _ = write!(
            message,
            "\n  line {}\n    recorded {}\n    drawn    {}",
            line + 1,
            shown(&old),
            shown(&new)
        );
    }
    Err(message)
}

/// A window that is not there: the bars of the app around one tab.
struct Screen {
    ctx: egui::Context,
    size: egui::Vec2,
    /// The one the tab bar marks.
    tab: Tab,
    time: f64,
    /// What the last frame painted.
    record: String,
    texts: Vec<(String, egui::Pos2)>,
}

impl Screen {
    fn new(size: egui::Vec2, dark: bool, tab: Tab) -> Self {
        let ctx = egui::Context::default();
        ctx.set_visuals(if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        Self {
            ctx,
            size,
            tab,
            time: 0.0,
            record: String::new(),
            texts: Vec::new(),
        }
    }

    fn settle(&mut self, mut page: impl FnMut(&mut egui::Ui)) {
        for _ in 0..SETTLE_FRAMES {
            self.frame(Vec::new(), &mut page);
        }
    }

    /// Clicks the last text reading `text`, then moves the pointer away.
    fn click(&mut self, text: &str, mut page: impl FnMut(&mut egui::Ui)) {
        let pos = self
            .texts
            .iter()
            .rfind(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text:?} is not drawn"))
            .1;
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            self.frame(events, &mut page);
        }
        self.frame(vec![egui::Event::PointerGone], &mut page);
        self.settle(page);
    }

    fn frame(&mut self, events: Vec<egui::Event>, page: &mut impl FnMut(&mut egui::Ui)) {
        self.time += 0.5;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut tab = self.tab;
        let output = self.ctx.run_ui(input, |ui| {
            tab_bar(ui, &mut tab);
            status_bar(ui, 3, VOICE_COUNT, Some(metrics()));
            egui::CentralPanel::default().show_inside(ui, |ui| page(ui));
        });
        self.record.clear();
        self.texts.clear();
        for clipped in &output.shapes {
            self.add(&clipped.shape, clipped.clip_rect);
        }
    }

    fn add(&mut self, shape: &Shape, clip: Rect) {
        let line = match shape {
            Shape::Noop => return,
            Shape::Vec(shapes) => {
                for shape in shapes {
                    self.add(shape, clip);
                }
                return;
            }
            Shape::Text(text) => {
                if text.galley.text().is_empty() {
                    return;
                }
                let area = text.galley.rect.translate(text.pos.to_vec2());
                self.texts
                    .push((text.galley.text().to_owned(), area.center()));
                let mut styles: Vec<String> = Vec::new();
                for section in &text.galley.job.sections {
                    let format = &section.format;
                    let mut color = text.override_text_color.unwrap_or(format.color);
                    if color == Color32::PLACEHOLDER {
                        color = text.fallback_color;
                    }
                    let style = format!(
                        "{}@{}{}",
                        hex(color.gamma_multiply(text.opacity_factor)),
                        number(format.font_id.size),
                        if format.font_id.family == egui::FontFamily::Monospace {
                            "mono"
                        } else {
                            ""
                        }
                    );
                    if !styles.contains(&style) {
                        styles.push(style);
                    }
                }
                format!(
                    "text {} {} {:?}",
                    rect(area),
                    styles.join(","),
                    text.galley.text()
                )
            }
            Shape::Rect(shape) => {
                if !visible(shape.fill, shape.stroke.width, shape.stroke.color)
                    && shape.brush.is_none()
                {
                    return;
                }
                format!(
                    "rect {} fill {} stroke {} {} {:?} round {:?}",
                    rect(shape.rect),
                    hex(shape.fill),
                    number(shape.stroke.width),
                    hex(shape.stroke.color),
                    shape.stroke_kind,
                    [
                        shape.corner_radius.nw,
                        shape.corner_radius.ne,
                        shape.corner_radius.sw,
                        shape.corner_radius.se
                    ],
                )
            }
            Shape::Circle(circle) => format!(
                "circle {} {} r {} fill {} stroke {} {}",
                number(circle.center.x),
                number(circle.center.y),
                number(circle.radius),
                hex(circle.fill),
                number(circle.stroke.width),
                hex(circle.stroke.color),
            ),
            Shape::LineSegment { points, stroke } => format!(
                "line {} stroke {} {}",
                outline(points),
                number(stroke.width),
                hex(stroke.color)
            ),
            Shape::Path(path) => format!(
                "path {} closed {} fill {} {}",
                outline(&path.points),
                path.closed,
                hex(path.fill),
                path_stroke(&path.stroke)
            ),
            Shape::QuadraticBezier(curve) => format!(
                "quadratic {} fill {} {}",
                outline(&curve.points),
                hex(curve.fill),
                path_stroke(&curve.stroke)
            ),
            Shape::CubicBezier(curve) => format!(
                "cubic {} fill {} {}",
                outline(&curve.points),
                hex(curve.fill),
                path_stroke(&curve.stroke)
            ),
            Shape::Mesh(mesh) => {
                let points: Vec<_> = mesh.vertices.iter().map(|vertex| vertex.pos).collect();
                let mut colors: Vec<String> = Vec::new();
                for vertex in &mesh.vertices {
                    let color = hex(vertex.color);
                    if !colors.contains(&color) {
                        colors.push(color);
                    }
                }
                format!("mesh {} {}", outline(&points), colors.join(","))
            }
            other => panic!("a kind of shape the record does not know: {other:?}"),
        };
        self.record.push_str(&line);
        // Only where the clip cuts it, as a scroll area or a narrow column does.
        if !clip.contains_rect(shape.visual_bounding_rect()) {
            let _ = write!(self.record, " clip {}", rect(clip));
        }
        self.record.push('\n');
    }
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
    patch: Program,
    edit_layer: LayerId,
    playback: LayerPlaybackStatus,
    sequencer: [SequencerPlaybackStatus; 2],
    pattern_view: PatternView,
    analysis_open: bool,
    patch_mgr: PatchManager,
    filter_type: FilterType,
    output_port: Option<&'static str>,
    monitor: Monitor,
    keyboard: ComputerKeyboard,
    history: History,
    history_open: bool,
    browser: PatchBrowser,
}

impl ParamsPage {
    fn new() -> Self {
        let library = tempfile::tempdir().unwrap();
        let mut patch_mgr = patch_store::open_at(library.path());
        let patch = Program::default();
        for name in ["Bass/Deep", "Pads/Slow", "Lead"] {
            let path = LibraryPath::parse(name).unwrap();
            patch_mgr.save(&path, &patch).unwrap();
        }
        patch_mgr.set_loaded_patch("", &patch);
        Self {
            engine: Engine::new(),
            library,
            state: ParamsState::default(),
            patch,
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
            patch_mgr,
            filter_type: FilterType::OtaCascade,
            output_port: None,
            monitor: Monitor::default(),
            keyboard: ComputerKeyboard::new(false),
            history: History::default(),
            history_open: false,
            browser: PatchBrowser::default(),
        }
    }

    fn split_program(&mut self) {
        self.patch.mode = LayerMode::Split;
        self.patch.set_split_point(52);
        self.edit_layer = LayerId::B;
        self.playback = LayerPlaybackStatus {
            mode: LayerMode::Split,
            edit_layer: LayerId::B,
            rendered_mask: 0b11,
            degraded: true,
        };
        let layer = self.patch.layer_mut(LayerId::B);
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
        self.patch_mgr
            .set_loaded_patch("Bass/Deep", &Program::default());
        self.history = fixed_history(&self.library, &self.patch);
        self.history_open = true;
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        params::show(
            ui,
            &mut self.state,
            &mut self.patch,
            &mut self.edit_layer,
            self.playback,
            self.sequencer,
            &mut self.pattern_view,
            &self.engine.bridge.control,
            &mut self.analysis_open,
            &mut self.patch_mgr,
            &mut self.filter_type,
            self.output_port,
            &mut self.monitor,
            &mut self.keyboard,
            &mut self.history,
            &mut self.history_open,
            &mut self.browser,
        );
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
        );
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

fn visible(fill: Color32, stroke_width: f32, stroke: Color32) -> bool {
    fill != Color32::TRANSPARENT || (stroke_width > 0.0 && stroke != Color32::TRANSPARENT)
}

/// The box around the points, and their count, ends and mean, which move when
/// a knob turns or a mark changes.
fn outline(points: &[egui::Pos2]) -> String {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return "empty".to_owned();
    };
    let sum = points
        .iter()
        .fold(egui::Vec2::ZERO, |sum, point| sum + point.to_vec2());
    let mean = sum / points.len() as f32;
    format!(
        "{} n {} from {} {} to {} {} mean {} {}",
        rect(Rect::from_points(points)),
        points.len(),
        number(first.x),
        number(first.y),
        number(last.x),
        number(last.y),
        number(mean.x),
        number(mean.y),
    )
}

fn path_stroke(stroke: &PathStroke) -> String {
    let color = match &stroke.color {
        ColorMode::Solid(color) => hex(*color),
        ColorMode::UV(_) => "by position".to_owned(),
    };
    format!("stroke {} {color}", number(stroke.width))
}

fn rect(rect: Rect) -> String {
    format!(
        "[{} {} {} {}]",
        number(rect.min.x),
        number(rect.min.y),
        number(rect.width()),
        number(rect.height())
    )
}

fn number(value: f32) -> String {
    // Adding zero turns -0.0 into 0.0.
    format!("{:.1}", (value * 10.0).round() / 10.0 + 0.0)
}

fn hex(color: Color32) -> String {
    let [r, g, b, a] = color.to_array();
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}
