//! The controls of Chimera's panel. Each shows one parameter of the patch, and sends
//! what the user changes to the engine and the hardware. The knobs have the menu of
//! MIDI learn.

use eframe::egui;

use synth_chimera::{
    ExciterEngine, ParamId, Patch, ResonatorEngine, comb_tuning_semitones, delay_time_seconds,
    delay_tone_hz, envelope_seconds, fm_fine_semitones, glide_seconds, lfo_rate_hz,
    reverb_decay_seconds, reverb_tone_hz, unison_width_cents, wavetable_detune_cents,
};
use synth_core::param::ParamKind;
use synth_desktop_core::{
    layout::CONTROL_CELL_H,
    midi_learn::{KnobAction, knob_menu},
    widgets::{
        KNOB_SIZE,
        choice::choice_combo,
        dial::dial_label,
        discrete::discrete_knob,
        framed_selectable, framed_selectable_sized, knob, knob_custom,
        modulation::{amount_drag, slot_button},
        shape::shape_selector,
        units::{format_hz_with_unit, format_seconds_display, parse_hz_text, parse_seconds_text},
    },
};

use crate::{midi::MidiInput, output::Control};

/// The height that a knob takes above its label.
const DIAL_H: f32 = KNOB_SIZE + 4.0;

/// The patch that the controls of one frame show and change.
pub struct Controls<'a> {
    pub patch: &'a mut Patch,
    control: &'a Control,
    midi: &'a MidiInput,
    /// Those drawn that a controller can learn.
    learnable: Vec<ParamId>,
}

impl<'a> Controls<'a> {
    pub fn new(patch: &'a mut Patch, control: &'a Control, midi: &'a MidiInput) -> Self {
        Self {
            patch,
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
        self.patch.set_param(id, value);
        self.control.set_param(id, value);
    }

    /// A knob, which shows what its position means where that is a time or a pitch.
    pub fn knob(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let spec = id.spec();
        let default = Patch::default().param(id);
        let label = self.knob_label(id);
        let edit_id = egui::Id::new(("chimera_knob", id));
        let mut value = self.patch.param(id);
        let dial = match Law::of(id) {
            Some(law) => knob_custom(
                ui,
                &|| label.to_owned(),
                &|position| (law.show)((law.value)(position)),
                &|text, position| law.position(text, position, [spec.min, spec.max]),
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

    /// A knob that steps through the names of a choice.
    pub fn stepped(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let (names, current) = self.choice(id);
        let mut index = current;
        let (changed, dial) = discrete_knob(
            ui,
            self.knob_label(id),
            &mut index,
            &names,
            Patch::default().param(id) as usize,
            egui::Id::new(("chimera_stepped", id)),
        );
        if changed {
            self.send(id, index as f32);
        }
        self.learnable(ui, id, dial);
    }

    /// A choice of few as buttons side by side, with its name under them as under a
    /// knob. A controller can learn it.
    pub fn segments(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let (names, current) = self.choice(id);
        let label = self.knob_label(id);
        let mut chosen = None;
        let buttons = labelled(ui, label, |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let mut buttons: Option<egui::Response> = None;
            for (index, name) in names.iter().enumerate() {
                let button = framed_selectable(ui, current == index, *name);
                if button.clicked() {
                    chosen = Some(index);
                }
                buttons = Some(match buttons {
                    Some(others) => others.union(button),
                    None => button,
                });
            }
            buttons
        });
        if let Some(index) = chosen {
            self.send(id, index as f32);
        }
        if let Some(buttons) = buttons {
            self.learnable(ui, id, buttons);
        }
    }

    /// A choice of few as buttons side by side that carry its names.
    pub fn switch(&mut self, ui: &mut egui::Ui, id: ParamId, size: egui::Vec2) {
        let (names, current) = self.choice(id);
        let mut buttons: Option<egui::Response> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for (index, name) in names.iter().enumerate() {
                let button = framed_selectable_sized(ui, size, current == index, *name);
                if button.clicked() {
                    self.send(id, index as f32);
                }
                buttons = Some(match buttons.take() {
                    Some(others) => others.union(button),
                    None => button,
                });
            }
        });
        if let Some(buttons) = buttons {
            drawn(ui, id, &buttons);
            buttons.on_hover_text(id.spec().description);
        }
    }

    /// A drop-down list of a choice.
    pub fn combo(&mut self, ui: &mut egui::Ui, id: ParamId, width: f32) {
        let spec = id.spec();
        let ParamKind::Choice { count, label } = spec.kind else {
            return;
        };
        let current = self.patch.param(id) as usize;
        let salt = ("chimera_choice", id);
        let combo = choice_combo(ui, salt, width, current, 0..count, label);
        if let Some(index) = combo.inner {
            self.send(id, index as f32);
        }
        drawn(ui, id, &combo.response);
        combo.response.on_hover_text(spec.description);
    }

    /// A list in a cell as high as a knob, with its name where a knob has it.
    pub fn labelled_combo(&mut self, ui: &mut egui::Ui, id: ParamId, width: f32) {
        labelled(ui, label(id), |ui| self.combo(ui, id, width));
    }

    /// The waveforms of the LFO.
    pub fn shapes(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let (mut names, current) = self.choice(id);
        for name in &mut names {
            // As the other instruments write it, so that it fits its button.
            if *name == "Reverse Saw" {
                *name = "Rev Saw";
            }
        }
        let shapes = shape_selector(ui, &names, current);
        if let Some(index) = shapes.inner {
            self.send(id, index as f32);
        }
        drawn(ui, id, &shapes.response);
        shapes.response.on_hover_text(id.spec().description);
    }

    /// A button that carries its name, lit while the parameter is on.
    pub fn toggle(&mut self, ui: &mut egui::Ui, id: ParamId, size: egui::Vec2) {
        let on = self.patch.param(id) > 0.0;
        let button = framed_selectable_sized(ui, size, on, label(id));
        if button.clicked() {
            self.send(id, f32::from(u8::from(!on)));
        }
        drawn(ui, id, &button);
        button.on_hover_text(id.spec().description);
    }

    /// The numbered button that switches a route: filled while the route is on
    /// and has a source.
    pub fn route_switch(
        &mut self,
        ui: &mut egui::Ui,
        id: ParamId,
        number: usize,
        has_source: bool,
    ) {
        let on = self.patch.param(id) > 0.0;
        let button = slot_button(ui, number, on && has_source, egui::Sense::click());
        if button.clicked() {
            self.send(id, f32::from(u8::from(!on)));
        }
        drawn(ui, id, &button);
        button.on_hover_text(match (on, has_source) {
            (false, _) => "Off: click to switch it on",
            (true, false) => "On: choose a source",
            (true, true) => "On: click to switch it off",
        });
    }

    /// The amount of a route.
    pub fn amount(&mut self, ui: &mut egui::Ui, id: ParamId) {
        let mut value = self.patch.param(id);
        let number = amount_drag(ui, &mut value);
        if number.changed() {
            self.send(id, value);
        }
        drawn(ui, id, &number);
        number.on_hover_text(id.spec().description);
    }

    /// The hover text and the menu of a control that a controller can turn.
    fn learnable(&mut self, ui: &mut egui::Ui, id: ParamId, control: egui::Response) {
        self.learnable.push(id);
        drawn(ui, id, &control);
        let mut control = control.on_hover_text(id.spec().description);
        if id == ParamId::DelayTime {
            control = control.on_disabled_hover_text("Set Sync to Off to turn it");
        }
        match knob_menu(ui, &control, self.midi.learning_of(id)) {
            Some(KnobAction::Reset) => self.send(id, Patch::default().param(id)),
            Some(KnobAction::Learn) => self.midi.learn(Some(id)),
            Some(KnobAction::CancelLearn) => self.midi.learn(None),
            Some(KnobAction::Forget) => self.midi.forget(id),
            None => {}
        }
    }

    /// The name under a knob, or what it waits for.
    fn knob_label(&self, id: ParamId) -> &'static str {
        if self.midi.learning() == Some(id) {
            "Turn…"
        } else {
            label(id)
        }
    }

    /// The names of a choice, and which one the patch has.
    fn choice(&self, id: ParamId) -> (Vec<&'static str>, usize) {
        let ParamKind::Choice { count, label } = id.spec().kind else {
            return (Vec::new(), 0);
        };
        (
            (0..count).map(label).collect(),
            self.patch.param(id) as usize,
        )
    }
}

/// The name on a control. What the title of its module says is left out.
pub fn label(id: ParamId) -> &'static str {
    let spec = id.spec();
    match id {
        ParamId::ExciterLevel | ParamId::ResonatorLevel => "Level",
        ParamId::LfoEnabled | ParamId::Lfo2Enabled => "On",
        ParamId::LfoRate
        | ParamId::LfoSyncDivision
        | ParamId::Lfo2Rate
        | ParamId::Lfo2SyncDivision => "Freq",
        ParamId::LfoClockSync | ParamId::Lfo2ClockSync => "Clk Sync",
        // The name that other instruments have for it.
        ParamId::LfoRetrigger | ParamId::Lfo2Retrigger => "Key Sync",
        ParamId::EnvelopeAttack | ParamId::Envelope2Attack => "Attack",
        ParamId::EnvelopeDecay | ParamId::Envelope2Decay => "Decay",
        ParamId::EnvelopeSustain | ParamId::Envelope2Sustain => "Sustain",
        ParamId::EnvelopeRelease | ParamId::Envelope2Release => "Release",
        ParamId::ArpEnabled => "On",
        ParamId::ArpRange => "Range",
        ParamId::ArpRepeats => "Repeats",
        ParamId::ArpRelatch => "Relatch",
        ParamId::ArpHold => "Hold",
        ParamId::PlayMode => "Mode",
        ParamId::UnisonDetune => "Detune",
        ParamId::VoiceSpread => "Spread",
        ParamId::DelayMix | ParamId::ReverbMix => "Mix",
        ParamId::DelayTime => "Time",
        ParamId::DelaySync => "Sync",
        ParamId::DelayFeedback => "Feedback",
        ParamId::DelayTone | ParamId::ReverbTone => "Tone",
        ParamId::ReverbDecay => "Decay",
        // "Saw Width" and the like: the module says which engine.
        _ if is_engine_setting(id) => spec
            .label
            .split_once(' ')
            .map_or(spec.label, |(_, name)| name),
        _ => spec.label,
    }
}

fn is_engine_setting(id: ParamId) -> bool {
    let mut exciters = ExciterEngine::ALL.into_iter();
    let mut resonators = ResonatorEngine::ALL.into_iter();
    exciters.any(|engine| engine.settings().contains(&id))
        || resonators.any(|engine| engine.settings().contains(&id))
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
    egui::Id::new("chimera_places")
}

#[cfg_attr(not(test), expect(unused_variables, reason = "only the tests look"))]
fn drawn(ui: &egui::Ui, id: ParamId, control: &egui::Response) {
    #[cfg(test)]
    ui.data_mut(|data| {
        let places: &mut Vec<(ParamId, egui::Rect)> = data.get_temp_mut_or_default(places_id());
        places.push((id, control.rect));
    });
}

/// What the position of a knob means, for one that does not show the position.
pub struct Law {
    value: fn(f32) -> f32,
    show: fn(f32) -> String,
    /// What is typed, in the unit of `value`; the value shown says the unit of a
    /// bare number.
    parse: fn(&str, f32) -> Option<f32>,
}

const LFO_RATE: Law = Law::hertz(lfo_rate_hz);
const GLIDE_TIME: Law = Law::seconds(glide_seconds);
const DELAY_TONE: Law = Law::hertz(delay_tone_hz);
const REVERB_TONE: Law = Law::hertz(reverb_tone_hz);
const ENVELOPE_TIME: Law = Law::seconds(envelope_seconds);
const DELAY_TIME: Law = Law::seconds(delay_time_seconds);
const REVERB_DECAY: Law = Law::seconds(reverb_decay_seconds);
const FM_FINE: Law = Law::semitones(fm_fine_semitones);
const COMB_TUNING: Law = Law::semitones(comb_tuning_semitones);
const UNISON_DETUNE: Law = Law {
    value: unison_width_cents,
    show: |cents| format!("{cents:.1} ct"),
    parse: |text, _| text.trim().trim_end_matches("ct").trim().parse().ok(),
};
const WAVETABLE_DETUNE: Law = Law {
    value: wavetable_detune_cents,
    show: |cents| format!("{cents:.1} ct"),
    parse: |text, _| text.trim().trim_end_matches("ct").trim().parse().ok(),
};

impl Law {
    fn of(id: ParamId) -> Option<&'static Self> {
        Some(match id {
            ParamId::LfoRate | ParamId::Lfo2Rate => &LFO_RATE,
            ParamId::PlayGlide => &GLIDE_TIME,
            ParamId::DelayTone => &DELAY_TONE,
            ParamId::ReverbTone => &REVERB_TONE,
            ParamId::EnvelopeAttack
            | ParamId::EnvelopeDecay
            | ParamId::EnvelopeRelease
            | ParamId::Envelope2Attack
            | ParamId::Envelope2Decay
            | ParamId::Envelope2Release => &ENVELOPE_TIME,
            ParamId::DelayTime => &DELAY_TIME,
            ParamId::ReverbDecay => &REVERB_DECAY,
            ParamId::FmFine => &FM_FINE,
            ParamId::CombTuning => &COMB_TUNING,
            ParamId::WavetableDetune => &WAVETABLE_DETUNE,
            ParamId::UnisonDetune => &UNISON_DETUNE,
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

    const fn semitones(value: fn(f32) -> f32) -> Self {
        Self {
            value,
            show: |semitones| format!("{semitones:+.2} st"),
            parse: |text, _| {
                let text = text.trim();
                let (number, scale) = match text.strip_suffix("ct") {
                    Some(cents) => (cents, 0.01),
                    None => (text.trim_end_matches("st"), 1.0),
                };
                Some(number.trim().parse::<f32>().ok()? * scale)
            },
        }
    }

    /// The position of the knob, between `min` and `max`, that comes nearest to
    /// what `text` says. `position` is where it is now.
    fn position(&self, text: &str, position: f32, [min, max]: [f32; 2]) -> Option<f32> {
        let value = (self.parse)(text, (self.value)(position))?;
        if value < 0.0 && min >= 0.0 {
            return None;
        }
        // Every law only rises.
        let (mut low, mut high) = (min, max);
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
    use synth_chimera::comb_tuning_semitones;

    use super::*;

    #[test]
    fn a_typed_time_or_rate_finds_its_place_on_the_knob() {
        for (law, text, value) in [
            (&LFO_RATE, "5 Hz", 5.0),
            (&LFO_RATE, "0.5", 0.5),
            (&ENVELOPE_TIME, "250 ms", 0.25),
            (&ENVELOPE_TIME, "2 s", 2.0),
            (&GLIDE_TIME, "500 ms", 0.5),
            (&DELAY_TONE, "2 kHz", 2_000.0),
            (&REVERB_TONE, "3", 3_000.0),
        ] {
            let position = law.position(text, 0.5, [0.0, 1.0]).unwrap();
            assert!(((law.value)(position) / value - 1.0).abs() < 1e-4, "{text}");
        }
        assert_eq!(ENVELOPE_TIME.position("soon", 0.5, [0.0, 1.0]), None);
        assert_eq!(LFO_RATE.position("-1", 0.5, [0.0, 1.0]), None);
        for (text, semitones) in [("-3 st", -3.0), ("50 ct", 0.5), ("0", 0.0), ("40", 12.0)] {
            let position = COMB_TUNING.position(text, 0.0, [-1.0, 1.0]).unwrap();
            let found = comb_tuning_semitones(position);
            assert!((found - semitones).abs() < 1e-3, "{text}: {found}");
        }
    }

    #[test]
    fn a_bare_number_is_in_the_unit_that_is_shown() {
        // At the start of the knob an envelope time shows milliseconds.
        let position = ENVELOPE_TIME.position("250", 0.0, [0.0, 1.0]).unwrap();
        let found = (ENVELOPE_TIME.value)(position);
        assert!((found - 0.25).abs() < 1e-3, "{found}");
    }

    #[test]
    fn no_name_under_a_control_is_longer_than_ten_characters() {
        for id in ParamId::ALL {
            // A route has no name of its own on the panel.
            if id.spec().group != "modulation" {
                assert!(label(id).len() <= 10, "{id:?}: {}", label(id));
            }
        }
    }
}
