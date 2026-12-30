//! The modules of Selkie's Sound tab in the order of the sound, the
//! exciter and the resonator, the modulators and their routes, and last the
//! arpeggiator, the effects and how the keys play.

use eframe::egui;

use noctum_core::param::ParamKind;
use noctum_desktop_core::{
    layout::{
        CONTROL_CELL_H, CONTROL_CELL_W, CONTROL_GAP, ClosingModule, ModulePanelPart, closing_row,
        control_cell, control_cell_sized, control_rows, fixed_panel_scroll, module_pair,
        module_panel, strong_label_column,
    },
    theme,
    widgets::{
        arpeggiator::{ArpCell, TOGGLE_SIZE, WIDE_TOGGLE_SIZE, arpeggiator_rows},
        units::format_hz_with_unit,
    },
};
use noctum_selkie::{MOD_ENABLED_PARAMS, MOD_SLOT_PARAMS, ModSource, ParamId, Patch, midi::KNOBS};

use crate::{midi::MidiInput, output::Control, ui::controls::Controls};

const ENGINE_LIST_WIDTH: f32 = 110.0;
const ROUTE_LIST_WIDTH: f32 = 104.0;
/// A route on one line: its number, two lists and its amount.
const ROUTE_WIDTH: f32 = 370.0;
const LFO_TOGGLE_SIZE: egui::Vec2 = egui::vec2(72.0, 22.0);
const LFO_NUMBER_SIZE: egui::Vec2 = egui::vec2(34.0, 28.0);
const ENVELOPE_NAME_WIDTH: f32 = 48.0;
/// Holds "Reverb".
const EFFECT_NAME_WIDTH: f32 = 48.0;
/// Of a knob of the exciter or the resonator: "Brightness" fits under it.
const SOURCE_CELL_WIDTH: f32 = 58.0;
/// Of the row of what only one engine has: a knob with its readout fits.
const SETTINGS_HEIGHT: f32 = CONTROL_CELL_H + 4.0;
/// Three knobs in their frame.
const PLAY_WIDTH: f32 = 188.0;
/// Mono, Poly and Legato side by side in that.
const PLAY_BUTTON_SIZE: egui::Vec2 = egui::vec2(52.0, 22.0);

/// Draws them, and sends what the user changes to the engine. `followed_bpm` is
/// the tempo of the MIDI clock while one is followed, in place of the patch's.
pub fn show(
    ui: &mut egui::Ui,
    patch: &mut Patch,
    control: &Control,
    midi: &MidiInput,
    followed_bpm: Option<f32>,
) {
    let mut controls = Controls::new(patch, control, midi);
    ui.spacing_mut().scroll.fade.strength = 0.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            sources(ui, &mut controls);
            ui.add_space(8.0);
            modulators(ui, &mut controls, followed_bpm);
            ui.add_space(8.0);
            module_panel(ui, "Modulation Matrix", |ui| routes(ui, &mut controls));
            ui.add_space(8.0);
            closing(ui, &mut controls);
        });
    controls.stop_unseen_learning();
}

/// The exciter and the resonator: the engine, its four knobs in the order of the
/// Micro's encoders, and under them what only the chosen engine has.
fn sources(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    let modules = [
        (ParamId::ExciterEngine, &KNOBS[0..4]),
        (ParamId::ResonatorEngine, &KNOBS[4..8]),
    ];
    let titles = ["Exciter", "Resonator"];
    module_pair(ui, "selkie_sources", titles, |index, part, ui| {
        let (engine, knobs) = modules[index];
        match part {
            ModulePanelPart::HeaderRight => controls.combo(ui, engine, ENGINE_LIST_WIDTH),
            ModulePanelPart::Contents => {
                let settings = if engine == ParamId::ExciterEngine {
                    controls.patch.exciter.engine.settings()
                } else {
                    controls.patch.resonator.engine.settings()
                };
                ui.spacing_mut().item_spacing.x = CONTROL_GAP;
                ui.horizontal_top(|ui| {
                    for &id in knobs {
                        control_cell_sized(ui, SOURCE_CELL_WIDTH, |ui| controls.knob(ui, id));
                    }
                });
                ui.add_space(6.0);
                // As high with no settings, so that nothing below moves.
                ui.horizontal_top(|ui| {
                    ui.set_min_height(SETTINGS_HEIGHT);
                    for &id in settings {
                        if matches!(id.spec().kind, ParamKind::Choice { .. }) {
                            controls.segments(ui, id);
                        } else {
                            control_cell_sized(ui, SOURCE_CELL_WIDTH, |ui| controls.knob(ui, id));
                        }
                    }
                });
            }
        }
    });
}

/// The parameters of one LFO and one envelope.
struct ModulatorPair {
    enabled: ParamId,
    wave: ParamId,
    rate: ParamId,
    division: ParamId,
    clock_sync: ParamId,
    retrigger: ParamId,
    envelope: [ParamId; 4],
}

const MODULATORS: [ModulatorPair; 2] = [
    ModulatorPair {
        enabled: ParamId::LfoEnabled,
        wave: ParamId::LfoWave,
        rate: ParamId::LfoRate,
        division: ParamId::LfoSyncDivision,
        clock_sync: ParamId::LfoClockSync,
        retrigger: ParamId::LfoRetrigger,
        envelope: [
            ParamId::EnvelopeAttack,
            ParamId::EnvelopeDecay,
            ParamId::EnvelopeSustain,
            ParamId::EnvelopeRelease,
        ],
    },
    ModulatorPair {
        enabled: ParamId::Lfo2Enabled,
        wave: ParamId::Lfo2Wave,
        rate: ParamId::Lfo2Rate,
        division: ParamId::Lfo2SyncDivision,
        clock_sync: ParamId::Lfo2ClockSync,
        retrigger: ParamId::Lfo2Retrigger,
        envelope: [
            ParamId::Envelope2Attack,
            ParamId::Envelope2Decay,
            ParamId::Envelope2Sustain,
            ParamId::Envelope2Release,
        ],
    },
];

/// One LFO at a time, chosen by its number, and both envelopes.
fn modulators(ui: &mut egui::Ui, controls: &mut Controls<'_>, followed_bpm: Option<f32>) {
    let titles = ["LFO", "Envelopes"];
    module_pair(ui, "selkie_modulators", titles, |index, part, ui| {
        if matches!(part, ModulePanelPart::HeaderRight) {
            return;
        }
        if index == 0 {
            let bpm = followed_bpm.unwrap_or(controls.patch.clock.bpm);
            ui.horizontal_top(|ui| {
                let shown = lfo_selector(ui, controls);
                ui.add_space(16.0);
                lfo(ui, controls, &MODULATORS[shown], bpm);
            });
        } else {
            ui.spacing_mut().item_spacing.x = CONTROL_GAP;
            for (number, pair) in (1..).zip(&MODULATORS) {
                ui.horizontal_top(|ui| {
                    strong_label_column(ui, ENVELOPE_NAME_WIDTH, &format!("Env {number}"));
                    for id in pair.envelope {
                        control_cell(ui, |ui| controls.knob(ui, id));
                    }
                });
            }
        }
    });
}

/// Where the number of the LFO on show is kept.
fn shown_lfo_id() -> egui::Id {
    egui::Id::new("selkie_shown_lfo")
}

/// The buttons that choose the LFO on show, each filled while a route takes its
/// LFO. Returns the one chosen, from 0.
fn lfo_selector(ui: &mut egui::Ui, controls: &Controls<'_>) -> usize {
    let mut shown = ui.data(|data| data.get_temp::<usize>(shown_lfo_id()).unwrap_or(0));
    let sources = [ModSource::Lfo, ModSource::Lfo2];
    ui.vertical(|ui| {
        ui.add_space(4.0);
        for (index, source) in sources.into_iter().enumerate() {
            let patch = &controls.patch;
            let in_use = patch
                .modulation
                .iter()
                .any(|route| route.source == source && patch.is_live(route));
            let selected = shown == index;
            let mut button = egui::Button::selectable(selected, format!("{}", index + 1))
                .frame_when_inactive(true);
            if in_use && !selected {
                button = button.fill(theme::active(ui.visuals()));
            }
            if ui.add_sized(LFO_NUMBER_SIZE, button).clicked() {
                shown = index;
                ui.data_mut(|data| data.insert_temp(shown_lfo_id(), index));
                ui.request_repaint();
            }
            ui.add_space(6.0);
        }
    });
    shown
}

/// `bpm` is the tempo in use.
fn lfo(ui: &mut egui::Ui, controls: &mut Controls<'_>, pair: &ModulatorPair, bpm: f32) {
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| controls.shapes(ui, pair.wave));
        ui.add_space(16.0);
        // Synced, the same knob steps through lengths in place of rates.
        let synced = controls.patch.param(pair.clock_sync) >= 0.5;
        control_cell(ui, |ui| {
            if synced {
                controls.stepped(ui, pair.division);
            } else {
                controls.knob(ui, pair.rate);
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            controls.toggle(ui, pair.enabled, LFO_TOGGLE_SIZE);
            controls.toggle(ui, pair.clock_sync, LFO_TOGGLE_SIZE);
            controls.toggle(ui, pair.retrigger, LFO_TOGGLE_SIZE);
            if synced {
                let patch = &controls.patch;
                let lfo = if pair.rate == ParamId::LfoRate {
                    patch.lfo
                } else {
                    patch.lfo2
                };
                let divide = patch.clock.divide;
                let cycles = lfo.sync_division.cycles_per_step();
                let quarters = 1.0 / (divide.steps_per_quarter() * cycles);
                ui.weak(length_text(quarters, lfo.hertz(bpm, divide)));
            }
        });
    });
}

/// What a length in steps comes to.
fn length_text(quarters: f32, hertz: f32) -> String {
    let unit = if quarters == 1.0 { "beat" } else { "beats" };
    // Rounded to thousandths, less the zeros at the end.
    let quarters = (quarters * 1_000.0).round() / 1_000.0;
    format!("= {quarters} {unit}, {}", format_hz_with_unit(hertz))
}

/// The routes of the matrix, in two columns where they fit.
fn routes(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    let columns = if ui.available_width() >= 2.0 * ROUTE_WIDTH {
        2
    } else {
        1
    };
    let rows = MOD_SLOT_PARAMS.len().div_ceil(columns);
    ui.columns(columns, |columns| {
        for (slot, params) in MOD_SLOT_PARAMS.into_iter().enumerate() {
            let ui = &mut columns[slot / rows];
            ui.horizontal(|ui| route(ui, controls, slot, params));
            ui.add_space(4.0);
        }
    });
}

fn route(ui: &mut egui::Ui, controls: &mut Controls<'_>, slot: usize, params: [ParamId; 3]) {
    let [source, destination, amount] = params;
    // The first source is Off.
    let has_source = controls.patch.param(source) > 0.0;
    controls.route_switch(ui, MOD_ENABLED_PARAMS[slot], slot + 1, has_source);
    controls.combo(ui, source, ROUTE_LIST_WIDTH);
    controls.combo(ui, destination, ROUTE_LIST_WIDTH);
    controls.amount(ui, amount);
}

fn closing(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    closing_row(
        ui,
        "Play",
        PLAY_WIDTH,
        |module, ui, single_row| match module {
            ClosingModule::Arpeggiator => arpeggiator(ui, controls, single_row),
            ClosingModule::Effects => effects(ui, controls),
            ClosingModule::Last => play(ui, controls),
        },
    );
}

fn arpeggiator(ui: &mut egui::Ui, controls: &mut Controls<'_>, single_row: bool) {
    arpeggiator_rows(ui, single_row, |cell, ui| match cell {
        ArpCell::On => controls.toggle(ui, ParamId::ArpEnabled, TOGGLE_SIZE),
        ArpCell::Range => controls.stepped(ui, ParamId::ArpRange),
        ArpCell::Choices => {
            let width = ui.available_width();
            controls.combo(ui, ParamId::ArpMode, width);
        }
        ArpCell::Hold => controls.toggle(ui, ParamId::ArpHold, TOGGLE_SIZE),
        ArpCell::Repeats => controls.stepped(ui, ParamId::ArpRepeats),
        ArpCell::Switches => controls.toggle(ui, ParamId::ArpRelatch, WIDE_TOGGLE_SIZE),
    });
}

/// The delay over the reverb.
fn effects(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    let width = EFFECT_NAME_WIDTH + 4.0 * CONTROL_CELL_W + 90.0 + 5.0 * CONTROL_GAP;
    fixed_panel_scroll(ui, "selkie_effects_scroll", width, |ui| {
        control_rows(ui, false, |ui, row| {
            if row == 0 {
                strong_label_column(ui, EFFECT_NAME_WIDTH, "Delay");
                control_cell(ui, |ui| controls.knob(ui, ParamId::DelayMix));
                // A synced delay takes no notice of its time.
                let free = controls.patch.param(ParamId::DelaySync) == 0.0;
                control_cell(ui, |ui| {
                    ui.add_enabled_ui(free, |ui| controls.knob(ui, ParamId::DelayTime));
                });
                controls.labelled_combo(ui, ParamId::DelaySync, 72.0);
                control_cell(ui, |ui| controls.knob(ui, ParamId::DelayFeedback));
                control_cell(ui, |ui| controls.knob(ui, ParamId::DelayTone));
            } else {
                strong_label_column(ui, EFFECT_NAME_WIDTH, "Reverb");
                for id in [
                    ParamId::ReverbMix,
                    ParamId::ReverbDecay,
                    ParamId::ReverbTone,
                ] {
                    control_cell(ui, |ui| controls.knob(ui, id));
                }
            }
        });
    });
}

/// How the keys play.
fn play(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    ui.spacing_mut().item_spacing.x = CONTROL_GAP;
    ui.horizontal_top(|ui| {
        for id in [KNOBS[8], KNOBS[9], ParamId::VoiceSpread] {
            control_cell(ui, |ui| controls.knob(ui, id));
        }
    });
    ui.horizontal_top(|ui| {
        control_cell(ui, |ui| controls.stepped(ui, ParamId::UnisonVoices));
        control_cell(ui, |ui| controls.knob(ui, ParamId::UnisonDetune));
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        controls.switch(ui, ParamId::PlayMode, PLAY_BUTTON_SIZE);
        controls.toggle(ui, ParamId::PlayLegato, PLAY_BUTTON_SIZE);
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use noctum_selkie::{ExciterEngine, ResonatorEngine};

    use super::*;
    use crate::{
        engine::{EngineAudio, EngineBridge},
        midi::CcMap,
        output::output,
        test_engine::{TestEngine, take_commands, test_engine},
        ui::controls::places_id,
    };

    const SCREEN: egui::Vec2 = egui::vec2(900.0, 1600.0);

    #[test]
    fn every_visible_parameter_is_on_the_page_and_moves() {
        for id in ParamId::ALL {
            let spec = id.spec();
            // The sequencer bar has those of the clock.
            if spec.hidden || matches!(id, ParamId::Bpm | ParamId::ClockDivide) {
                continue;
            }
            let mut panel = Panel::new();
            panel.show_state_of(id);
            let before = panel.patch;
            panel.change(id);

            assert_ne!(panel.patch.param(id), before.param(id), "{id:?}");
            assert_eq!(panel.engine.patch(), &panel.patch, "{id:?}");
            for other in ParamId::ALL.into_iter().filter(|other| *other != id) {
                assert_eq!(panel.patch.param(other), before.param(other), "{id:?}");
            }
        }
    }

    #[test]
    fn every_engine_can_be_chosen() {
        let mut panel = Panel::new();
        for engine in ExciterEngine::ALL {
            panel.choose(ParamId::ExciterEngine, engine.name());
            assert_eq!(panel.engine.patch().exciter.engine, engine);
        }
        for engine in ResonatorEngine::ALL {
            panel.choose(ParamId::ResonatorEngine, engine.name());
            assert_eq!(panel.engine.patch().resonator.engine, engine);
        }
        assert_eq!(panel.engine.patch(), &panel.patch);
    }

    #[test]
    fn nothing_is_cut_off_or_overlaps_in_a_narrow_window() {
        for width in [520.0, 620.0, SCREEN.x] {
            for (exciter, resonator, synced) in engine_states() {
                let mut panel = Panel::new();
                // Tall enough for the whole page, however its rows wrap.
                panel.screen = egui::vec2(width, 2.0 * SCREEN.y);
                panel.set_engines(exciter, resonator);
                panel.patch.lfo.clock_sync = synced;
                panel.settle();

                let what = format!("{exciter:?} into {resonator:?} at {width}");
                for (id, rect) in panel.places() {
                    assert!(
                        rect.left() >= 0.0 && rect.right() <= width,
                        "{what}: {id:?}"
                    );
                }
                for (index, text) in panel.texts.iter().enumerate() {
                    assert!(
                        text.clip.expand(0.5).contains_rect(text.rect),
                        "{what}: {:?} is cut off",
                        text.text
                    );
                    assert_eq!(text.lines, 1, "{what}: {:?} wraps", text.text);
                    for other in &panel.texts[index + 1..] {
                        let shared = text.rect.shrink(1.0).intersect(other.rect.shrink(1.0));
                        assert!(
                            !shared.is_positive(),
                            "{what}: {:?} overlaps {:?}",
                            text.text,
                            other.text
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn no_control_moves_when_an_engine_or_the_lfo_sync_changes() {
        let mut first: Option<BTreeMap<String, egui::Rect>> = None;
        let mut rate = None;
        for (exciter, resonator, synced) in engine_states() {
            let mut panel = Panel::new();
            panel.set_engines(exciter, resonator);
            panel.patch.lfo.clock_sync = synced;
            panel.settle();

            let mut places = BTreeMap::new();
            for (id, rect) in panel.places() {
                let is_setting =
                    exciter.settings().contains(&id) || resonator.settings().contains(&id);
                if matches!(id, ParamId::LfoRate | ParamId::LfoSyncDivision) {
                    assert_eq!(*rate.get_or_insert(rect), rect, "{id:?}");
                } else if !is_setting && !is_engine_list(id) {
                    places.insert(format!("{id:?}"), rect);
                }
            }
            let first = first.get_or_insert_with(|| places.clone());
            assert_eq!(first, &places, "{exciter:?} into {resonator:?}, {synced}");
        }
    }

    #[test]
    fn a_double_click_on_any_knob_brings_its_default() {
        for id in ParamId::ALL {
            let mut panel = Panel::new();
            panel.show_state_of(id);
            // The tempo is in the sequencer bar.
            if !panel.is_knob(id) || id == ParamId::Bpm {
                continue;
            }
            let spec = id.spec();
            let default = Patch::default().param(id);
            let far = if default - spec.min > spec.max - default {
                spec.min
            } else {
                spec.max
            };
            panel.patch.set_param(id, far);
            panel.engine.apply_patch(&panel.patch);
            panel.settle();

            panel.double_click(panel.place(id).center());

            assert_eq!(panel.patch.param(id), default, "{id:?}");
            assert_eq!(panel.engine.patch(), &panel.patch, "{id:?}");
        }
    }

    #[test]
    fn a_knob_learns_and_forgets_a_controller_from_its_menu() {
        let mut panel = Panel::new();
        let reverb = ParamId::ReverbMix;
        panel.open_menu(reverb);
        panel.find(
            "CC 1, 6–7, 38, 64, 68, 96–101, 120–127 have fixed meanings and CC 0 and 32 \
             select banks: none can be learnt.",
        );
        panel.click_text("MIDI Learn");
        assert_eq!(panel.midi.learning(), Some(reverb));
        panel.find("Turn…");

        panel.midi.handle(&[0xb0, 30, 1]);
        panel.settle();
        assert_eq!(panel.midi.map().controller(reverb), Some(30));
        assert_eq!(panel.midi.learning(), None);

        panel.open_menu(reverb);
        panel.click_text("Forget CC 30");
        assert_eq!(panel.midi.map().controller(reverb), None);

        panel.patch.reverb.mix = 1.0;
        panel.open_menu(reverb);
        panel.click_text("Reset");
        assert_eq!(panel.patch.reverb.mix, Patch::default().reverb.mix);
        assert_eq!(panel.engine.patch(), &panel.patch);
    }

    #[test]
    fn learning_can_be_stopped_from_the_menu() {
        let mut panel = Panel::new();
        panel.open_menu(ParamId::ExciterColour);
        panel.find("Forget CC 70");
        panel.click_text("MIDI Learn");
        panel.open_menu(ParamId::ExciterColour);
        panel.click_text("Stop Learning");
        assert_eq!(panel.midi.learning(), None);
        assert_eq!(panel.midi.map(), CcMap::default());
    }

    #[test]
    fn a_setting_of_an_engine_has_the_menu_too() {
        let mut panel = Panel::new();
        panel.choose(ParamId::ResonatorEngine, "Tube");
        panel.open_menu(ParamId::TubeReed);
        panel.click_text("MIDI Learn");
        assert_eq!(panel.midi.learning(), Some(ParamId::TubeReed));

        // Buttons do too.
        panel.midi.learn(None);
        panel.choose(ParamId::ResonatorEngine, "Filter");
        panel.open_menu(ParamId::FilterMode);
        panel.click_text("MIDI Learn");
        assert_eq!(panel.midi.learning(), Some(ParamId::FilterMode));
    }

    /// Else the next controller would move from its knob to a setting out of view.
    #[test]
    fn a_setting_that_goes_out_of_view_no_longer_learns() {
        let mut panel = Panel::new();
        panel.choose(ParamId::ResonatorEngine, "Tube");
        panel.midi.learn(Some(ParamId::TubeReed));
        panel.settle();
        assert_eq!(panel.midi.learning(), Some(ParamId::TubeReed));
        panel.choose(ParamId::ResonatorEngine, "Comb");
        assert_eq!(panel.midi.learning(), None);

        // A knob that stays keeps learning.
        panel.midi.learn(Some(ParamId::ResonatorDamping));
        panel.choose(ParamId::ResonatorEngine, "Tube");
        assert_eq!(panel.midi.learning(), Some(ParamId::ResonatorDamping));
    }

    #[test]
    fn a_synced_lfo_shows_what_its_length_comes_to() {
        let mut panel = Panel::new();
        // The first of the two LFOs.
        let shown = panel.texts.iter().find(|shown| shown.text == "Clk Sync");
        let at = shown.expect("a Clk Sync switch").rect.center();
        panel.click(at);
        assert!(panel.engine.patch().lfo.clock_sync);
        // A step is an eighth at 120 BPM.
        panel.find("= 0.5 beats, 4.00 Hz");
        panel.patch.lfo.sync_division = noctum_selkie::LfoSyncDivision::Steps2;
        panel.settle();
        panel.find("= 1 beat, 2.00 Hz");
        panel.followed_bpm = Some(90.0);
        panel.settle();
        panel.find("= 1 beat, 1.50 Hz");
    }

    #[test]
    fn a_synced_delay_holds_its_time() {
        let mut panel = Panel::new();
        panel.choose(ParamId::DelaySync, "1/4");
        let time = panel.patch.delay.time;
        let knob = panel.place(ParamId::DelayTime).center();
        panel.drag(knob, egui::vec2(0.0, 40.0));
        panel.drag(knob, egui::vec2(0.0, -80.0));
        assert_eq!(panel.patch.delay.time, time);
        assert_eq!(panel.engine.patch(), &panel.patch);
    }

    /// The panel, driven frame by frame, with an engine at the other end.
    struct Panel {
        ctx: egui::Context,
        patch: Patch,
        control: Control,
        audio: EngineAudio,
        midi: MidiInput,
        engine: TestEngine,
        texts: Vec<Text>,
        time: f64,
        /// The tempo of the MIDI clock, if it is followed.
        followed_bpm: Option<f32>,
        screen: egui::Vec2,
    }

    struct Text {
        text: String,
        rect: egui::Rect,
        clip: egui::Rect,
        lines: usize,
    }

    impl Panel {
        fn new() -> Self {
            let bridge = EngineBridge::new();
            let audio = bridge.rebind();
            let output = output();
            let mut panel = Self {
                ctx: egui::Context::default(),
                patch: Patch::default(),
                midi: MidiInput::new(bridge.control.clone(), output.clone(), CcMap::default()),
                control: Control {
                    engine: bridge.control,
                    output,
                    edit: 0,
                },
                audio,
                engine: test_engine(),
                texts: Vec::new(),
                time: 0.0,
                followed_bpm: None,
                screen: SCREEN,
            };
            panel.settle();
            panel
        }

        /// Frames until popups have gone and the rows have their heights.
        fn settle(&mut self) {
            for _ in 0..3 {
                self.frame(0.35, Vec::new());
            }
        }

        fn frame(&mut self, after: f64, events: Vec<egui::Event>) {
            self.time += after;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            self.ctx
                .data_mut(|data| data.remove::<Vec<(ParamId, egui::Rect)>>(places_id()));
            let output = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    show(
                        ui,
                        &mut self.patch,
                        &self.control,
                        &self.midi,
                        self.followed_bpm,
                    );
                });
            });
            self.texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(Text {
                        text: text.galley.text().to_owned(),
                        rect: text.visual_bounding_rect(),
                        clip: clipped.clip_rect,
                        lines: text.galley.rows.len(),
                    }),
                    _ => None,
                })
                .collect();
            take_commands(&mut self.audio, &mut self.engine);
        }

        /// Where each parameter is drawn.
        fn places(&self) -> Vec<(ParamId, egui::Rect)> {
            let places: Vec<(ParamId, egui::Rect)> = self
                .ctx
                .data_mut(|data| data.get_temp(places_id()))
                .unwrap_or_default();
            // The last of each, should a frame take two passes.
            let mut last: Vec<(ParamId, egui::Rect)> = Vec::new();
            for (id, rect) in places {
                last.retain(|(other, _)| *other != id);
                last.push((id, rect));
            }
            last
        }

        fn place(&self, id: ParamId) -> egui::Rect {
            let places = self.places();
            let found = places.iter().find(|(other, _)| *other == id);
            found
                .unwrap_or_else(|| panic!("{id:?} is not on the page"))
                .1
        }

        /// Sets up the patch so that `id` has a control on the page.
        fn show_state_of(&mut self, id: ParamId) {
            for engine in ExciterEngine::ALL {
                if engine.settings().contains(&id) {
                    self.patch.exciter.engine = engine;
                }
            }
            for engine in ResonatorEngine::ALL {
                if engine.settings().contains(&id) {
                    self.patch.resonator.engine = engine;
                }
            }
            self.patch.lfo.clock_sync = id == ParamId::LfoSyncDivision;
            self.patch.lfo2.clock_sync = id == ParamId::Lfo2SyncDivision;
            let second = id.spec().key.starts_with("lfo2_");
            self.ctx
                .data_mut(|data| data.insert_temp(shown_lfo_id(), usize::from(second)));
            self.engine.apply_patch(&self.patch);
            self.settle();
        }

        fn set_engines(&mut self, exciter: ExciterEngine, resonator: ResonatorEngine) {
            self.patch.exciter.engine = exciter;
            self.patch.resonator.engine = resonator;
        }

        /// Whether the control of `id` is a knob.
        fn is_knob(&self, id: ParamId) -> bool {
            match id.spec().kind {
                ParamKind::Toggle => false,
                ParamKind::Choice { .. } => matches!(
                    id,
                    ParamId::ArpRange
                        | ParamId::ArpRepeats
                        | ParamId::UnisonVoices
                        | ParamId::LfoSyncDivision
                        | ParamId::Lfo2SyncDivision
                ),
                _ => !is_amount(id),
            }
        }

        /// Changes `id` through its control, as a user would.
        fn change(&mut self, id: ParamId) {
            let before = self.patch.param(id);
            let at = self.place(id);
            match id.spec().kind {
                ParamKind::Toggle => self.click(at.center()),
                ParamKind::Choice { count, label } if !self.is_knob(id) => {
                    let other = label((before as usize + 1) % count);
                    let button = self
                        .texts
                        .iter()
                        .find(|text| text.text == other && at.contains(text.rect.center()))
                        .map(|text| text.rect.center());
                    match button {
                        Some(button) => self.click(button),
                        None => self.choose(id, other),
                    }
                }
                _ => {
                    let by = if is_amount(id) {
                        egui::vec2(40.0, 0.0)
                    } else {
                        // Far enough for a knob with few steps.
                        egui::vec2(0.0, -150.0)
                    };
                    self.drag(at.center(), by);
                    // It may have started at that end.
                    if self.patch.param(id) == before {
                        self.drag(at.center(), -by);
                    }
                }
            }
        }

        /// Opens the list of `id` and takes `name`.
        fn choose(&mut self, id: ParamId, name: &str) {
            self.click(self.place(id).center());
            // The list is drawn after the page.
            let found = self.texts.iter().rev().find(|text| text.text == name);
            let at = found.unwrap_or_else(|| panic!("no {name:?}")).rect.center();
            self.click(at);
        }

        fn open_menu(&mut self, id: ParamId) {
            let at = self.place(id).center();
            self.press(at, egui::PointerButton::Secondary);
            self.settle();
        }

        /// Where `text` is drawn, last if it is there twice: menus come last.
        fn find(&self, text: &str) -> egui::Pos2 {
            let found = self.texts.iter().rev().find(|shown| shown.text == text);
            let shown: Vec<_> = self.texts.iter().map(|shown| &shown.text).collect();
            found
                .unwrap_or_else(|| panic!("{text:?} not among {shown:?}"))
                .rect
                .center()
        }

        fn click_text(&mut self, text: &str) {
            self.click(self.find(text));
        }

        fn click(&mut self, at: egui::Pos2) {
            self.press(at, egui::PointerButton::Primary);
            self.settle();
        }

        fn press(&mut self, at: egui::Pos2, button: egui::PointerButton) {
            self.frame(0.35, vec![egui::Event::PointerMoved(at)]);
            self.frame(0.05, vec![pointer(at, button, true)]);
            self.frame(0.05, vec![pointer(at, button, false)]);
        }

        fn double_click(&mut self, at: egui::Pos2) {
            self.press(at, egui::PointerButton::Primary);
            self.frame(0.05, vec![pointer(at, egui::PointerButton::Primary, true)]);
            self.frame(0.05, vec![pointer(at, egui::PointerButton::Primary, false)]);
            self.settle();
        }

        fn drag(&mut self, from: egui::Pos2, by: egui::Vec2) {
            let primary = egui::PointerButton::Primary;
            self.frame(0.35, vec![egui::Event::PointerMoved(from)]);
            self.frame(0.35, vec![pointer(from, primary, true)]);
            self.frame(0.35, vec![egui::Event::PointerMoved(from + by)]);
            self.frame(0.35, vec![pointer(from + by, primary, false)]);
            self.settle();
        }
    }

    fn pointer(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Every exciter and every resonator, with the LFO free and synced.
    fn engine_states() -> impl Iterator<Item = (ExciterEngine, ResonatorEngine, bool)> {
        ExciterEngine::ALL.into_iter().flat_map(|exciter| {
            ResonatorEngine::ALL
                .into_iter()
                .flat_map(move |resonator| [false, true].map(|synced| (exciter, resonator, synced)))
        })
    }

    fn is_engine_list(id: ParamId) -> bool {
        matches!(id, ParamId::ExciterEngine | ParamId::ResonatorEngine)
    }

    fn is_amount(id: ParamId) -> bool {
        MOD_SLOT_PARAMS.iter().any(|[_, _, amount]| *amount == id)
    }
}
