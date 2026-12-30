//! The modules of Talos's Sound tab: the voices with their pads and their place in the
//! mix, what the selected voice plays, and what all of them share.

use eframe::egui;

use noctum_desktop_core::{
    layout::{
        CONTROL_CELL_W, CONTROL_GAP, ModulePanelPart, control_cell, control_cell_sized,
        equal_height_row, module_panel, module_panel_with_header, module_panel_with_width,
    },
    theme,
};
use noctum_talos::{FACTORY_SOUNDS, Kit, KitParam, Model, ParamId, Style, VOICES, VoiceParam};

use crate::{
    midi::MidiInput,
    output::Control,
    ui::controls::{Controls, drawn, of},
};

const VOICE_COLUMN_WIDTH: f32 = 100.0;
const COLUMN_GAP: f32 = 7.0;
const PAD_HEIGHT: f32 = 44.0;
const MUTE_HEIGHT: f32 = 22.0;
/// Of a knob of the drum: "Tightness" fits under it.
const DRUM_CELL_WIDTH: f32 = 54.0;
const MODEL_LIST_WIDTH: f32 = 90.0;
/// Room for all the controls of a voice in a row.
const VOICE_ROW_WIDTH: f32 = 720.0;
/// Two knobs in their frame.
const PAIR_WIDTH: f32 = 2.0 * CONTROL_CELL_W + CONTROL_GAP + 22.0;
/// The controls of the delay in theirs.
const DELAY_WIDTH: f32 = 3.0 * CONTROL_CELL_W + SYNC_LIST_WIDTH + 3.0 * CONTROL_GAP + 34.0;
const SYNC_LIST_WIDTH: f32 = 72.0;
/// The three knobs of the kit, as close as those of a drum.
const KIT_WIDTH: f32 = 3.0 * DRUM_CELL_WIDTH + 2.0 * CONTROL_GAP + 22.0;
/// Velocity at the bottom of a pad; at the top it is 1.
const SOFTEST: f32 = 0.2;

/// Draws them, and sends what the user changes to the engine. `selected` is the voice
/// that the second module shows.
pub fn show(
    ui: &mut egui::Ui,
    kit: &mut Kit,
    selected: &mut usize,
    control: &Control,
    midi: &MidiInput,
) {
    let mut controls = Controls::new(kit, control, midi);
    ui.spacing_mut().scroll.fade.strength = 0.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            module_panel(ui, "Voices", |ui| voices(ui, &mut controls, selected));
            ui.add_space(8.0);
            voice(ui, &mut controls, *selected);
            ui.add_space(8.0);
            shared(ui, &mut controls);
        });
    controls.stop_unseen_learning();
}

/// A column for each voice, in two rows where eight do not fit.
fn voices(ui: &mut egui::Ui, controls: &mut Controls<'_>, selected: &mut usize) {
    let all = VOICES as f32 * (VOICE_COLUMN_WIDTH + COLUMN_GAP) - COLUMN_GAP;
    let columns = if ui.available_width() >= all {
        VOICES
    } else {
        VOICES / 2
    };
    for first in (0..VOICES).step_by(columns) {
        if first > 0 {
            ui.add_space(12.0);
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            for index in first..first + columns {
                ui.vertical(|ui| {
                    ui.set_width(VOICE_COLUMN_WIDTH);
                    pad(ui, controls, index, selected);
                    mix(ui, controls, index);
                });
            }
        });
    }
}

/// Hits the voice as soon as it is pressed, and selects it.
fn pad(ui: &mut egui::Ui, controls: &Controls<'_>, voice: usize, selected: &mut usize) {
    let name = controls.kit.voices[voice].model.label();
    let mut button = egui::Button::new(format!("{}  {name}", voice + 1)).sense(egui::Sense::drag());
    if *selected == voice {
        button = button.fill(theme::active(ui.visuals()));
    }
    let size = egui::vec2(VOICE_COLUMN_WIDTH, PAD_HEIGHT);
    let pad = ui.add_sized(size, button);
    if pad.drag_started() {
        *selected = voice;
        let height = pad.interact_pointer_pos().map_or(1.0, |at| {
            (pad.rect.bottom() - at.y) / pad.rect.height().max(1.0)
        });
        let velocity = SOFTEST + (1.0 - SOFTEST) * height.clamp(0.0, 1.0);
        controls.control.press(controls.kit, voice, velocity);
    }
    if pad.drag_stopped() {
        controls.control.release(voice);
    }
    pad.on_hover_text("Plays the voice, harder towards the top, and selects it");
}

/// How the voice goes into the mix.
fn mix(ui: &mut egui::Ui, controls: &mut Controls<'_>, voice: usize) {
    ui.add_space(4.0);
    for params in [
        [VoiceParam::Level, VoiceParam::Pan],
        [VoiceParam::Delay, VoiceParam::Reverb],
    ] {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = VOICE_COLUMN_WIDTH - 2.0 * CONTROL_CELL_W;
            for param in params {
                control_cell(ui, |ui| controls.knob(ui, of(voice, param)));
            }
        });
    }
    let size = egui::vec2(VOICE_COLUMN_WIDTH, MUTE_HEIGHT);
    controls.toggle(ui, of(voice, VoiceParam::Mute), size);
}

/// What one voice plays.
fn voice(ui: &mut egui::Ui, controls: &mut Controls<'_>, voice: usize) {
    let title = format!("Voice {}", voice + 1);
    module_panel_with_header(ui, &title, 0.0, |part, ui| match part {
        ModulePanelPart::HeaderRight => {
            sounds(ui, controls, voice);
            models(ui, controls, voice);
        }
        ModulePanelPart::Contents => {
            ui.spacing_mut().item_spacing.x = CONTROL_GAP;
            if ui.available_width() >= VOICE_ROW_WIDTH {
                ui.horizontal_top(|ui| {
                    drum(ui, controls, voice);
                    playing(ui, controls, voice);
                });
            } else {
                ui.horizontal_top(|ui| drum(ui, controls, voice));
                ui.horizontal_top(|ui| playing(ui, controls, voice));
            }
        }
    });
}

/// The list of the models by their style.
fn models(ui: &mut egui::Ui, controls: &mut Controls<'_>, voice: usize) {
    let id = of(voice, VoiceParam::Model);
    let current = controls.kit.voices[voice].model;
    let mut chosen = None;
    let list = egui::ComboBox::from_id_salt("talos_model")
        .width(MODEL_LIST_WIDTH)
        .height(500.0)
        .selected_text(current.label())
        .show_ui(ui, |ui| {
            let mut style = None;
            for model in Model::ALL {
                if style != Some(model.style()) {
                    style = Some(model.style());
                    ui.weak(match model.style() {
                        Style::Analog => "Analog",
                        Style::Modal => "Modal",
                        Style::Particle => "Particle",
                    });
                }
                let row = ui.selectable_label(model == current, model.label());
                if row.clicked() {
                    chosen = Some(model);
                }
            }
        });
    drawn(ui, id, &list.response);
    list.response.on_hover_text("The drum that the voice plays");
    if let Some(model) = chosen {
        let index = Model::ALL.iter().position(|it| *it == model);
        controls.send(id, index.unwrap_or_default() as f32);
    }
}

/// The factory sounds of the model, each a place of all its knobs.
fn sounds(ui: &mut egui::Ui, controls: &mut Controls<'_>, voice: usize) {
    let settings = controls.kit.voices[voice];
    let sounds = FACTORY_SOUNDS.iter();
    let menu = ui.menu_button("Sounds", |ui| {
        for sound in sounds.filter(|sound| sound.model == settings.model) {
            let current = sound.knobs == settings.knobs;
            if ui.selectable_label(current, sound.name).clicked() {
                controls.kit.voices[voice].knobs = sound.knobs;
                controls.control.play_kit(controls.kit);
                ui.close();
            }
        }
    });
    menu.response
        .on_hover_text("Sets the knobs of the drum to a factory sound");
}

fn drum(ui: &mut egui::Ui, controls: &mut Controls<'_>, voice: usize) {
    for param in [
        VoiceParam::Tune,
        VoiceParam::Decay,
        VoiceParam::Color,
        VoiceParam::Shape,
        VoiceParam::Own1,
        VoiceParam::Own2,
        VoiceParam::Drive,
    ] {
        control_cell_sized(ui, DRUM_CELL_WIDTH, |ui| {
            controls.knob(ui, of(voice, param));
        });
    }
}

/// When it plays and when it ends.
fn playing(ui: &mut egui::Ui, controls: &mut Controls<'_>, voice: usize) {
    controls.segments(ui, of(voice, VoiceParam::Choke));
    control_cell(ui, |ui| controls.note(ui, of(voice, VoiceParam::Note)));
}

/// What all voices go through, side by side, the reverb below in a narrow window.
fn shared(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    let modules = [
        ("Kit", KIT_WIDTH),
        ("Delay", DELAY_WIDTH),
        ("Reverb", PAIR_WIDTH),
    ];
    let width: f32 = modules.iter().map(|(_, width)| width + COLUMN_GAP).sum();
    let in_a_row = if ui.available_width() < width { 2 } else { 3 };
    for (row, modules) in modules.chunks(in_a_row).enumerate() {
        equal_height_row(ui, ("talos_shared", row), |ui, min_height| {
            let mut height = 0.0_f32;
            for &(title, width) in modules {
                let module = module_panel_with_width(ui, width, title, min_height, |ui| {
                    ui.spacing_mut().item_spacing.x = CONTROL_GAP;
                    ui.horizontal_top(|ui| match title {
                        "Kit" => {
                            for param in [KitParam::Drive, KitParam::Coupling, KitParam::Level] {
                                control_cell_sized(ui, DRUM_CELL_WIDTH, |ui| {
                                    controls.knob(ui, ParamId::Kit(param));
                                });
                            }
                        }
                        "Delay" => delay(ui, controls),
                        _ => knobs(ui, controls, &[KitParam::ReverbDecay, KitParam::ReverbTone]),
                    });
                });
                height = height.max(module);
            }
            height
        });
    }
}

fn delay(ui: &mut egui::Ui, controls: &mut Controls<'_>) {
    let sync = ParamId::Kit(KitParam::DelaySync);
    controls.labelled_combo(ui, sync, SYNC_LIST_WIDTH);
    // A synced delay takes no notice of its time.
    let free = controls.kit.param(sync) == 0.0;
    ui.add_enabled_ui(free, |ui| knobs(ui, controls, &[KitParam::DelayTime]));
    knobs(
        ui,
        controls,
        &[KitParam::DelayFeedback, KitParam::DelayTone],
    );
}

fn knobs(ui: &mut egui::Ui, controls: &mut Controls<'_>, params: &[KitParam]) {
    for &param in params {
        control_cell(ui, |ui| controls.knob(ui, ParamId::Kit(param)));
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::param::ParamKind;

    use super::*;
    use crate::{
        engine::{EngineAudio, EngineBridge},
        midi::CcMap,
        output::output,
        test_engine::{TestEngine, take_commands, test_engine},
        ui::controls::places_id,
    };

    const SCREEN: egui::Vec2 = egui::vec2(900.0, 1200.0);

    #[test]
    fn every_parameter_is_on_the_page_and_moves_alone() {
        for id in ParamId::all() {
            // The tempo is in the sequencer bar.
            if id == ParamId::Kit(KitParam::Bpm) {
                continue;
            }
            let mut panel = Panel::new();
            if let ParamId::Voice(voice, _) = id {
                panel.selected = voice.into();
            }
            if id == ParamId::Kit(KitParam::DelayTime) {
                panel.kit.set_param(ParamId::Kit(KitParam::DelaySync), 0.0);
                panel.engine.set_kit(&panel.kit);
            }
            panel.settle();
            let before = panel.kit;
            panel.change(id);

            assert_ne!(panel.kit.param(id), before.param(id), "{id:?}");
            assert_eq!(panel.engine.kit(), &panel.kit, "{id:?}");
            let is_model = matches!(id, ParamId::Voice(_, VoiceParam::Model));
            for other in ParamId::all().filter(|other| *other != id && !is_model) {
                assert_eq!(panel.kit.param(other), before.param(other), "{id:?}");
            }
        }
    }

    #[test]
    fn every_model_and_every_factory_sound_can_be_chosen() {
        let mut panel = Panel::new();
        for sound in &FACTORY_SOUNDS {
            panel.click(panel.place(of(0, VoiceParam::Model)).center());
            panel.click(panel.find(sound.model.label()));
            panel.click(panel.find("Sounds"));
            panel.click(panel.find(sound.name));
            let voice = panel.kit.voices[0];
            assert_eq!((voice.model, voice.knobs), (sound.model, sound.knobs));
            assert_eq!(panel.engine.kit(), &panel.kit);
        }
    }

    #[test]
    fn a_pad_plays_its_voice_and_selects_it() {
        let mut panel = Panel::new();
        let at = panel.find("7  Plate");
        panel.frame(0.1, vec![egui::Event::PointerMoved(at)]);
        panel.frame(0.1, vec![pointer(at, egui::PointerButton::Primary, true)]);
        assert_eq!(panel.engine.active_voice_count(), 1);
        panel.frame(0.1, vec![pointer(at, egui::PointerButton::Primary, false)]);
        panel.settle();
        panel.find("Voice 7");
        panel.find("Rattle");
    }

    #[test]
    fn nothing_is_cut_off_or_overlaps_in_a_narrow_window() {
        for width in [560.0, 760.0, SCREEN.x] {
            for model in Model::ALL {
                let mut panel = Panel::new();
                panel.screen.x = width;
                for voice in &mut panel.kit.voices {
                    voice.change_model(model);
                }
                panel.settle();
                let what = format!("{model:?} at {width}");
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
    fn a_knob_learns_and_forgets_a_controller_from_its_menu() {
        let mut panel = Panel::new();
        let drive = ParamId::Kit(KitParam::Drive);
        panel.open_menu(drive);
        panel.click(panel.find("MIDI Learn"));
        assert_eq!(panel.midi.learning(), Some(drive));
        panel.find("Turn…");
        panel.midi.handle(&[0xb0, 20, 1]);
        panel.settle();
        assert_eq!(panel.midi.map().controller(drive), Some(20));

        panel.open_menu(drive);
        panel.click(panel.find("Forget CC 20"));
        assert_eq!(panel.midi.map().controller(drive), None);

        // To what its model starts with.
        let decay = of(0, VoiceParam::Decay);
        panel.kit.set_param(decay, 1.0);
        panel.open_menu(decay);
        panel.click(panel.find("Reset"));
        let default = Model::Kick.default_knobs().decay;
        assert_eq!(panel.kit.voices[0].knobs.decay, default);
        assert_eq!(panel.engine.kit().voices[0].knobs.decay, default);
    }

    /// Else the next controller would move from its knob to one out of view.
    #[test]
    fn a_knob_that_goes_out_of_view_no_longer_learns() {
        let mut panel = Panel::new();
        panel.midi.learn(Some(of(0, VoiceParam::Tune)));
        panel.settle();
        assert!(panel.midi.learning().is_some());
        panel.selected = 1;
        panel.settle();
        assert_eq!(panel.midi.learning(), None);
    }

    /// The panel, driven frame by frame, with an engine at the other end.
    struct Panel {
        ctx: egui::Context,
        kit: Kit,
        selected: usize,
        control: Control,
        audio: EngineAudio,
        midi: MidiInput,
        engine: TestEngine,
        texts: Vec<Text>,
        time: f64,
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
                kit: Kit::default(),
                selected: 0,
                midi: MidiInput::new(bridge.control.clone(), output.clone(), CcMap::default()),
                control: Control {
                    engine: bridge.control,
                    output,
                },
                audio,
                engine: test_engine(),
                texts: Vec::new(),
                time: 0.0,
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
                        &mut self.kit,
                        &mut self.selected,
                        &self.control,
                        &self.midi,
                    );
                });
            });
            let texts = output.shapes.iter();
            self.texts = texts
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
            self.ctx
                .data_mut(|data| data.get_temp(places_id()))
                .unwrap_or_default()
        }

        /// The last, should a frame take two passes.
        fn place(&self, id: ParamId) -> egui::Rect {
            let places = self.places();
            let found = places.iter().rev().find(|(other, _)| *other == id);
            found
                .unwrap_or_else(|| panic!("{id:?} is not on the page"))
                .1
        }

        /// Changes `id` through its control, as a user would.
        fn change(&mut self, id: ParamId) {
            let before = self.kit.param(id);
            let at = self.place(id).center();
            match id.spec().kind {
                ParamKind::Toggle => self.click(at),
                ParamKind::Choice { .. } if matches!(id, ParamId::Voice(_, VoiceParam::Choke)) => {
                    // The middle one of five.
                    self.click(at);
                }
                ParamKind::Choice { count, label } => {
                    self.click(at);
                    self.click(self.find(label((before as usize + 1) % count)));
                }
                _ => {
                    // Far enough for a knob with few steps.
                    let by = egui::vec2(0.0, -60.0);
                    self.drag(at, by);
                    // It may have started at that end.
                    if self.kit.param(id) == before {
                        self.drag(at, -by);
                    }
                }
            }
        }

        fn open_menu(&mut self, id: ParamId) {
            self.press(self.place(id).center(), egui::PointerButton::Secondary);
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

        fn click(&mut self, at: egui::Pos2) {
            self.press(at, egui::PointerButton::Primary);
            self.settle();
        }

        fn press(&mut self, at: egui::Pos2, button: egui::PointerButton) {
            self.frame(0.35, vec![egui::Event::PointerMoved(at)]);
            self.frame(0.05, vec![pointer(at, button, true)]);
            self.frame(0.05, vec![pointer(at, button, false)]);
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
}
