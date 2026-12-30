//! The controls of Talos's panel. Each shows one parameter of the kit, and sends what
//! the user changes to the engine and the hardware. The knobs have the menu of MIDI
//! learn.

use eframe::egui;

use noctum_core::param::ParamKind;
use noctum_desktop_core::{
    layout::CONTROL_CELL_H,
    mcp::notes::note_name,
    midi_learn::{KnobAction, knob_menu},
    widgets::{
        KNOB_SIZE,
        choice::choice_combo,
        dial::dial_label,
        discrete::discrete_knob,
        framed_selectable_sized, knob, knob_custom,
        segmented::segment,
        units::{format_hz_with_unit, format_seconds_display, parse_hz_text, parse_seconds_text},
    },
};
use noctum_talos::{
    FIRST_VOICE_NOTE, Kit, KitParam, ParamId, VoiceParam, VoiceSettings, delay_time_seconds,
    delay_tone_hz, reverb_decay_seconds, reverb_tone_hz,
};

use crate::{midi::MidiInput, output::Control, ui::sequencer::param_name};

/// The height that a knob takes above its label.
const DIAL_H: f32 = KNOB_SIZE + 4.0;

/// The kit that the controls of one frame show and change.
pub struct Controls<'a> {
    pub kit: &'a mut Kit,
    pub control: &'a Control,
    midi: &'a MidiInput,
    /// Those drawn that a controller can learn.
    learnable: Vec<ParamId>,
}

impl<'a> Controls<'a> {
    pub fn new(kit: &'a mut Kit, control: &'a Control, midi: &'a MidiInput) -> Self {
        Self {
            kit,
            control,
            midi,
            learnable: Vec::new(),
        }
    }

    /// After the whole page: a knob that is not on it any more would take the next
    /// controller that moves, maybe that of a knob in view.
    pub fn stop_unseen_learning(&self) {
        if let Some(id) = self.midi.learning()
            && !self.learnable.contains(&id)
        {
            self.midi.learn(None);
        }
    }

    pub fn send(&mut self, id: ParamId, value: f32) {
        self.kit.set_param(id, value);
        self.control.set_param(id, value);
    }

    /// A knob, which shows what its position means where that is a time or a frequency.
    pub fn knob(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let spec = id.spec();
        let default = self.default_of(id);
        let label = self.knob_label(id);
        let edit_id = egui::Id::new(("talos_knob", id.index().0));
        let mut value = self.kit.param(id);
        let dial = match Law::of(id) {
            Some(law) => knob_custom(
                ui,
                &|| label.to_owned(),
                &|position| (law.show)((law.value)(position)),
                &|text, position| law.position(text, position),
                &mut value,
                spec.min..=spec.max,
                default,
                edit_id,
            ),
            None => knob(
                ui,
                label,
                &mut value,
                spec.min..=spec.max,
                default,
                0.0,
                edit_id,
            ),
        };
        if dial.changed() {
            self.send(id, value);
        }
        self.learnable(ui, id, dial);
    }

    /// The knob of the note that plays a voice.
    pub fn note(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let names: Vec<_> = (FIRST_VOICE_NOTE..=127).map(note_name).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let index = |note: f32| note as usize - usize::from(FIRST_VOICE_NOTE);
        let mut chosen = index(self.kit.param(id));
        let (changed, dial) = discrete_knob(
            ui,
            self.knob_label(id),
            &mut chosen,
            &names,
            index(self.default_of(id)),
            egui::Id::new(("talos_note", id.index().0)),
        );
        if changed {
            self.send(id, (chosen + usize::from(FIRST_VOICE_NOTE)) as f32);
        }
        let dial = dial.on_hover_text(id.spec().description);
        self.learnable(ui, id, dial);
    }

    /// A choice of few as buttons side by side, with its name under them as under a
    /// knob. A controller can learn it.
    pub fn segments(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let ParamKind::Choice { count, label } = id.spec().kind else {
            return;
        };
        let current = self.kit.param(id) as usize;
        let name = self.knob_label(id);
        let mut chosen = None;
        let buttons = labelled(ui, name, |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            (0..count)
                .map(|index| {
                    let button = egui::Button::selectable(current == index, label(index));
                    let button = ui.add(segment(ui, button, index, count));
                    if button.clicked() {
                        chosen = Some(index);
                    }
                    button
                })
                .reduce(|others, button| others.union(button))
        });
        if let Some(index) = chosen {
            self.send(id, index as f32);
        }
        if let Some(buttons) = buttons {
            let buttons = buttons.on_hover_text(id.spec().description);
            self.learnable(ui, id, buttons);
        }
    }

    /// A list in a cell as high as a knob, with its name where a knob has it.
    pub fn labelled_combo(&mut self, ui: &mut egui::Ui, id: ParamId, width: f32) {
        let ParamKind::Choice { count, label } = id.spec().kind else {
            return;
        };
        let name = self.name(id);
        labelled(ui, name, |ui| {
            let current = self.kit.param(id) as usize;
            let salt = ("talos_choice", id.index().0);
            let combo = choice_combo(ui, salt, width, current, 0..count, label);
            if let Some(index) = combo.inner {
                self.send(id, index as f32);
            }
            drawn(ui, id, &combo.response);
        });
    }

    /// A button that carries its name, lit while the parameter is on. A controller can
    /// learn it.
    pub fn toggle(&mut self, ui: &mut egui::Ui, id: ParamId, size: egui::Vec2) {
        let on = self.kit.param(id) > 0.0;
        let button = framed_selectable_sized(ui, size, on, self.knob_label(id));
        if button.clicked() {
            self.send(id, f32::from(u8::from(!on)));
        }
        self.learnable(ui, id, button);
    }

    /// The menu of a control that a controller can turn.
    fn learnable(&mut self, ui: &mut egui::Ui, id: ParamId, control: egui::Response) {
        self.learnable.push(id);
        drawn(ui, id, &control);
        match knob_menu(ui, &control, self.midi.learning_of(id)) {
            Some(KnobAction::Reset) => self.send(id, self.default_of(id)),
            Some(KnobAction::Learn) => self.midi.learn(Some(id)),
            Some(KnobAction::CancelLearn) => self.midi.learn(None),
            Some(KnobAction::Forget) => self.midi.forget(id),
            None => {}
        }
    }

    /// For a voice, what its model starts with.
    fn default_of(&self, id: ParamId) -> f32 {
        let mut kit = Kit::default();
        for (voice, now) in kit.voices.iter_mut().zip(&self.kit.voices) {
            *voice = VoiceSettings::new(now.model);
        }
        kit.param(id)
    }

    /// The name under a knob, or what it waits for.
    fn knob_label(&self, id: ParamId) -> &'static str {
        if self.midi.learning() == Some(id) {
            "Turn…"
        } else {
            self.name(id)
        }
    }

    /// The name on a control. What the title of its module says is left out.
    fn name(&self, id: ParamId) -> &'static str {
        match id {
            ParamId::Voice(voice, param) => param_name(self.kit, voice.into(), param),
            ParamId::Kit(param) => match param {
                KitParam::Bpm => "BPM",
                KitParam::Drive => "Drive",
                KitParam::Level => "Level",
                KitParam::Coupling => "Coupling",
                KitParam::DelayTime => "Time",
                KitParam::DelaySync => "Sync",
                KitParam::DelayFeedback => "Feedback",
                KitParam::DelayTone | KitParam::ReverbTone => "Tone",
                KitParam::ReverbDecay => "Decay",
            },
        }
    }
}

/// The parameter of a voice.
pub fn of(voice: usize, param: VoiceParam) -> ParamId {
    ParamId::Voice(voice as u8, param)
}

/// What `add` draws where a knob has its dial, and `name` under it where a knob has
/// its label.
fn labelled<R>(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.set_min_height(CONTROL_CELL_H);
        ui.spacing_mut().item_spacing.y = 0.0;
        let row = ui.allocate_ui_with_layout(
            egui::vec2(0.0, DIAL_H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_height(DIAL_H);
                add(ui)
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(row.response.rect.width(), 0.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| dial_label(ui, name),
        );
        row.inner
    })
    .inner
}

/// Where each parameter was drawn in the last frame, for the tests.
#[cfg(test)]
pub(super) fn places_id() -> egui::Id {
    egui::Id::new("talos_places")
}

#[cfg_attr(not(test), expect(unused_variables, reason = "only the tests look"))]
pub(super) fn drawn(ui: &egui::Ui, id: ParamId, control: &egui::Response) {
    #[cfg(test)]
    ui.data_mut(|data| {
        let places: &mut Vec<(ParamId, egui::Rect)> = data.get_temp_mut_or_default(places_id());
        places.push((id, control.rect));
    });
}

/// What the position of a knob means, for one that does not show the position.
struct Law {
    value: fn(f32) -> f32,
    show: fn(f32) -> String,
    /// What is typed, in the unit of `value`; the value shown says the unit of a
    /// bare number.
    parse: fn(&str, f32) -> Option<f32>,
}

const DELAY_TIME: Law = Law::seconds(delay_time_seconds);
const DELAY_TONE: Law = Law::hertz(delay_tone_hz);
const REVERB_DECAY: Law = Law::seconds(reverb_decay_seconds);
const REVERB_TONE: Law = Law::hertz(reverb_tone_hz);

impl Law {
    fn of(id: ParamId) -> Option<&'static Self> {
        Some(match id {
            ParamId::Kit(KitParam::DelayTime) => &DELAY_TIME,
            ParamId::Kit(KitParam::DelayTone) => &DELAY_TONE,
            ParamId::Kit(KitParam::ReverbDecay) => &REVERB_DECAY,
            ParamId::Kit(KitParam::ReverbTone) => &REVERB_TONE,
            _ => return None,
        })
    }

    const fn hertz(value: fn(f32) -> f32) -> Self {
        Self {
            value,
            show: format_hz_with_unit,
            parse: parse_hz_text,
        }
    }

    const fn seconds(value: fn(f32) -> f32) -> Self {
        Self {
            value,
            show: format_seconds_display,
            parse: parse_seconds_text,
        }
    }

    /// The position of the knob, from 0 to 1, that comes nearest to what `text` says.
    /// `position` is where it is now.
    fn position(&self, text: &str, position: f32) -> Option<f32> {
        let value = (self.parse)(text, (self.value)(position))?;
        if value < 0.0 {
            return None;
        }
        // Every law only rises.
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..32 {
            let middle = 0.5 * (low + high);
            if (self.value)(middle) < value {
                low = middle;
            } else {
                high = middle;
            }
        }
        Some(high)
    }
}

#[cfg(test)]
mod tests {
    use noctum_talos::Model;

    use super::*;

    #[test]
    fn a_typed_time_or_frequency_finds_its_place_on_the_knob() {
        for (law, text, value) in [
            (&DELAY_TIME, "250 ms", 0.25),
            (&REVERB_DECAY, "2 s", 2.0),
            (&DELAY_TONE, "2 kHz", 2_000.0),
            (&REVERB_TONE, "3", 3_000.0),
        ] {
            let position = law.position(text, 0.5).unwrap();
            assert!(((law.value)(position) / value - 1.0).abs() < 1e-4, "{text}");
        }
        assert_eq!(DELAY_TIME.position("soon", 0.5), None);
        assert_eq!(DELAY_TIME.position("-1", 0.5), None);
    }

    #[test]
    fn no_name_under_a_knob_is_longer_than_ten_characters() {
        for name in Model::ALL.into_iter().flat_map(Model::own_knobs) {
            assert!(name.len() <= 10, "{name}");
        }
    }
}
