//! The playing panel: an exciter and a resonator column, each an engine selector and
//! four knobs, in the order the Micro's four encoders will use, a row for how
//! the keys play and one for the clock, and under them, folded away until asked
//! for, the settings that only the chosen engines have, the modulation (the LFO,
//! the envelope and the routes), the arpeggiator and the effects.

use eframe::egui;

use synth_chimera::{
    MOD_SLOT_PARAMS, ParamId, Patch, comb_tuning_semitones, delay_time_seconds, envelope_seconds,
    fm_fine_semitones, lfo_rate_hz, midi::KNOBS, reverb_decay_seconds, wavetable_detune_cents,
};
use synth_core::param::ParamKind;
use synth_desktop_core::{
    midi::MidiInputEntry,
    widgets::{framed_selectable, knob, knob_custom},
};

use crate::{engine::EngineControl, midi::MidiState};

/// One column of the panel.
struct Module {
    title: &'static str,
    engine: ParamId,
    knobs: [ParamId; 4],
}

const MODULES: [Module; 2] = [
    Module {
        title: "Exciter",
        engine: ParamId::ExciterEngine,
        knobs: [KNOBS[0], KNOBS[1], KNOBS[2], KNOBS[3]],
    },
    Module {
        title: "Resonator",
        engine: ParamId::ResonatorEngine,
        knobs: [KNOBS[4], KNOBS[5], KNOBS[6], KNOBS[7]],
    },
];

/// Under both columns: how the keys play.
const PLAY_KNOBS: [ParamId; 2] = [KNOBS[8], KNOBS[9]];

const ENVELOPE_KNOBS: [(ParamId, &str); 4] = [
    (ParamId::EnvelopeAttack, "Attack"),
    (ParamId::EnvelopeDecay, "Decay"),
    (ParamId::EnvelopeSustain, "Sustain"),
    (ParamId::EnvelopeRelease, "Release"),
];

/// Where the tempo comes from.
pub struct Clock<'a> {
    /// The tempo of the MIDI clock, while one is followed.
    pub followed_bpm: Option<f32>,
    /// The input whose clock is followed; `None` for the patch's tempo. The
    /// panel changes it, and the caller acts on that.
    pub source: Option<String>,
    pub inputs: &'a [MidiInputEntry],
}

impl Clock<'_> {
    fn bpm(&self, patch: &Patch) -> f32 {
        self.followed_bpm.unwrap_or(patch.clock.bpm)
    }
}

/// Draws the panel, and sends what the user changes to the engine. Returns
/// whether a section was just opened, which needs more room.
pub fn show(
    ui: &mut egui::Ui,
    patch: &mut Patch,
    control: &EngineControl,
    midi: &MidiState,
    clock: &mut Clock<'_>,
) -> bool {
    ui.columns(MODULES.len(), |columns| {
        for (ui, module) in columns.iter_mut().zip(&MODULES) {
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.heading(module.title);
                choice_buttons(ui, module.engine, patch, control);
                ui.add_space(8.0);
                ui.columns(module.knobs.len(), |knobs| {
                    for (ui, &id) in knobs.iter_mut().zip(&module.knobs) {
                        ui.vertical_centered(|ui| mapped_knob(ui, id, patch, control, midi));
                    }
                });
            });
        }
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.heading("Play");
            for id in PLAY_KNOBS {
                ui.add_space(24.0);
                ui.vertical(|ui| mapped_knob(ui, id, patch, control, midi));
            }
            ui.add_space(24.0);
            let id = ParamId::PlayLegato;
            toggle(ui, id, id.spec().label, patch, control);
            toggle(ui, ParamId::ArpEnabled, "Arp", patch, control);
        });
    });
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        clock_row(ui, patch, control, clock);
    });
    let mut shows_settings = false;
    let more = section(ui, "More", |ui| {
        shows_settings = true;
        engine_settings(ui, patch, control, midi);
    });
    // A setting that is no longer in view would take the next controller that
    // moves, maybe that of a knob.
    if let Some(id) = midi.learning()
        && !KNOBS.contains(&id)
        && !(shows_settings && has_setting(patch, id))
    {
        midi.learn(None);
    }
    let bpm = clock.bpm(patch);
    let modulation = section(ui, "Modulation", |ui| {
        sources(ui, patch, control, bpm);
        ui.add_space(8.0);
        routes(ui, patch, control);
    });
    let arpeggiator = section(ui, "Arpeggiator", |ui| arp(ui, patch, control));
    let effects = section(ui, "Effects", |ui| effects(ui, patch, control));
    more || modulation || arpeggiator || effects
}

/// Whether `id` is a setting of one of the chosen engines.
fn has_setting(patch: &Patch, id: ParamId) -> bool {
    patch.exciter.engine.settings().contains(&id) || patch.resonator.engine.settings().contains(&id)
}

/// What only the chosen engines have, each under its column.
fn engine_settings(
    ui: &mut egui::Ui,
    patch: &mut Patch,
    control: &EngineControl,
    midi: &MidiState,
) {
    let engines = [
        (patch.exciter.engine.name(), patch.exciter.engine.settings()),
        (
            patch.resonator.engine.name(),
            patch.resonator.engine.settings(),
        ),
    ];
    ui.columns(engines.len(), |columns| {
        for (ui, (engine, settings)) in columns.iter_mut().zip(engines) {
            ui.strong(engine);
            if settings.is_empty() {
                ui.weak("No settings of its own");
                continue;
            }
            ui.columns(settings.len(), |settings_columns| {
                for (ui, &id) in settings_columns.iter_mut().zip(settings) {
                    ui.vertical_centered(|ui| engine_setting(ui, id, engine, patch, control, midi));
                }
            });
        }
    });
}

fn engine_setting(
    ui: &mut egui::Ui,
    id: ParamId,
    engine: &str,
    patch: &mut Patch,
    control: &EngineControl,
    midi: &MidiState,
) {
    let spec = id.spec();
    // The heading already says which engine it is of.
    let label = spec.label.strip_prefix(engine).unwrap_or(spec.label).trim();
    if let ParamKind::Choice { .. } = spec.kind {
        ui.label(label).on_hover_text(spec.description);
        choice_list(ui, id, patch, control);
    } else {
        let law = match id {
            ParamId::FmFine => &FM_FINE,
            ParamId::WavetableDetune => &WAVETABLE_DETUNE,
            ParamId::CombTuning => &COMB_TUNING,
            _ => &POSITION,
        };
        law_knob(ui, id, label, law, patch, control);
    }
    controller_label(ui, id, midi);
}

/// A folded group. Returns whether it was just opened.
fn section(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) -> bool {
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        let section = egui::CollapsingHeader::new(title).show(ui, content);
        section.header_response.clicked() && !section.fully_open()
    })
    .inner
}

/// The tempo and the step that the arpeggiator, the LFO and the delay share, and
/// where the tempo comes from.
fn clock_row(ui: &mut egui::Ui, patch: &mut Patch, control: &EngineControl, clock: &mut Clock<'_>) {
    ui.horizontal_wrapped(|ui| {
        ui.heading("Clock");
        ui.add_space(24.0);
        ui.label("BPM");
        let mut bpm = clock.bpm(patch);
        let spec = ParamId::Bpm.spec();
        let drag = ui
            .add_enabled(
                clock.followed_bpm.is_none(),
                egui::DragValue::new(&mut bpm)
                    .range(spec.min..=spec.max)
                    .speed(0.5)
                    .fixed_decimals(0),
            )
            .on_hover_text(spec.description)
            .on_disabled_hover_text("The tempo of the MIDI clock");
        if drag.changed() {
            send(ParamId::Bpm, bpm, patch, control);
        }
        ui.add_space(16.0);
        ui.label("Division")
            .on_hover_text(ParamId::ClockDivide.spec().description);
        choice_list(ui, ParamId::ClockDivide, patch, control);
        ui.add_space(16.0);
        ui.label("Source").on_hover_text(
            "The patch's tempo, or the MIDI clock of an input. Not kept in patches.",
        );
        let name = |source: &Option<String>| match source {
            Some(port) => format!("MIDI: {port}"),
            None => "Internal".to_owned(),
        };
        egui::ComboBox::from_id_salt("clock_source")
            .selected_text(name(&clock.source))
            .show_ui(ui, |ui| {
                let inputs = clock.inputs.iter().map(|entry| Some(entry.port.clone()));
                for choice in [None].into_iter().chain(inputs) {
                    let text = name(&choice);
                    ui.selectable_value(&mut clock.source, choice, text);
                }
            });
    });
}

/// What the arpeggiator plays; [`clock_row`] has how fast.
fn arp(ui: &mut egui::Ui, patch: &mut Patch, control: &EngineControl) {
    choice_buttons(ui, ParamId::ArpMode, patch, control);
    ui.horizontal_wrapped(|ui| {
        for (id, label) in [
            (ParamId::ArpRange, "Range"),
            (ParamId::ArpRepeats, "Repeats"),
        ] {
            ui.label(label).on_hover_text(id.spec().description);
            choice_list(ui, id, patch, control);
        }
        toggle(ui, ParamId::ArpHold, "Hold", patch, control);
        toggle(ui, ParamId::ArpRelatch, "Relatch", patch, control);
    });
}

fn effects(ui: &mut egui::Ui, patch: &mut Patch, control: &EngineControl) {
    ui.horizontal(|ui| {
        ui.strong("Delay");
        ui.vertical(|ui| param_knob(ui, ParamId::DelayMix, patch, control));
        ui.vertical(|ui| {
            // A synced delay takes no notice of its time.
            let free = patch.param(ParamId::DelaySync) == 0.0;
            ui.add_enabled_ui(free, |ui| {
                law_knob(ui, ParamId::DelayTime, "Time", &DELAY_TIME, patch, control);
            });
        });
        ui.vertical(|ui| {
            ui.label("Sync");
            choice_list(ui, ParamId::DelaySync, patch, control);
        });
        for id in [ParamId::DelayFeedback, ParamId::DelayTone] {
            ui.vertical(|ui| param_knob(ui, id, patch, control));
        }
    });
    ui.horizontal(|ui| {
        ui.strong("Reverb");
        ui.vertical(|ui| param_knob(ui, ParamId::ReverbMix, patch, control));
        ui.vertical(|ui| {
            let id = ParamId::ReverbDecay;
            law_knob(ui, id, "Decay", &REVERB_DECAY, patch, control);
        });
        ui.vertical(|ui| param_knob(ui, ParamId::ReverbTone, patch, control));
    });
}

/// The LFO and the envelope. `bpm` is the tempo in use.
fn sources(ui: &mut egui::Ui, patch: &mut Patch, control: &EngineControl, bpm: f32) {
    ui.horizontal(|ui| {
        ui.strong("LFO");
        // A synced LFO takes no notice of its rate.
        let synced = patch.lfo.clock_sync;
        ui.add_enabled_ui(!synced, |ui| {
            ui.vertical(|ui| law_knob(ui, ParamId::LfoRate, "Rate", &LFO_RATE, patch, control));
        });
        ui.vertical(|ui| {
            choice_buttons(ui, ParamId::LfoWave, patch, control);
            ui.horizontal(|ui| {
                toggle(ui, ParamId::LfoRetrigger, "Retrigger", patch, control);
                toggle(ui, ParamId::LfoClockSync, "Clock Sync", patch, control);
                ui.add_enabled_ui(synced, |ui| {
                    let id = ParamId::LfoSyncDivision;
                    ui.label("Length").on_hover_text(id.spec().description);
                    choice_list(ui, id, patch, control);
                });
                if synced {
                    let divide = patch.clock.divide;
                    let quarters = 1.0
                        / (divide.steps_per_quarter() * patch.lfo.sync_division.cycles_per_step());
                    ui.weak(length_text(quarters, patch.lfo.hertz(bpm, divide)));
                }
            });
        });
    });
    ui.horizontal(|ui| {
        ui.strong("Envelope");
        for (id, label) in ENVELOPE_KNOBS {
            ui.add_space(8.0);
            ui.vertical(|ui| {
                if id == ParamId::EnvelopeSustain {
                    param_knob(ui, id, patch, control);
                } else {
                    law_knob(ui, id, label, &ENVELOPE_TIME, patch, control);
                }
            });
        }
    });
}

/// What a length in steps comes to.
fn length_text(quarters: f32, hertz: f32) -> String {
    let unit = if quarters == 1.0 { "beat" } else { "beats" };
    // Rounded to thousandths, less the zeros at the end.
    let quarters = (quarters * 1_000.0).round() / 1_000.0;
    format!("= {quarters} {unit}, {}", (LFO_RATE.show)(hertz))
}

/// One row for each route of the matrix.
fn routes(ui: &mut egui::Ui, patch: &mut Patch, control: &EngineControl) {
    egui::Grid::new("modulation_routes")
        .num_columns(4)
        .show(ui, |ui| {
            for heading in ["", "Source", "Destination", "Amount"] {
                ui.weak(heading);
            }
            ui.end_row();
            for (slot, [source, destination, amount]) in MOD_SLOT_PARAMS.into_iter().enumerate() {
                ui.weak((slot + 1).to_string());
                choice_list(ui, source, patch, control);
                choice_list(ui, destination, patch, control);
                let mut value = patch.param(amount);
                let slider = ui.add(egui::Slider::new(&mut value, -1.0..=1.0).fixed_decimals(2));
                if slider.double_clicked() {
                    value = 0.0;
                }
                if value != patch.param(amount) {
                    send(amount, value, patch, control);
                }
                ui.end_row();
            }
        });
}

/// A knob that shows what its position means, and takes that typed in.
struct Law {
    value: fn(f32) -> f32,
    show: fn(f32) -> String,
    /// What a typed number is multiplied by, by its unit.
    unit: fn(&str) -> f32,
}

const LFO_RATE: Law = Law {
    value: lfo_rate_hz,
    show: |hertz| {
        if hertz < 10.0 {
            format!("{hertz:.2} Hz")
        } else {
            format!("{hertz:.1} Hz")
        }
    },
    unit: |_| 1.0,
};

const ENVELOPE_TIME: Law = Law::seconds(envelope_seconds);
const DELAY_TIME: Law = Law::seconds(delay_time_seconds);
const REVERB_DECAY: Law = Law::seconds(reverb_decay_seconds);

const POSITION: Law = Law {
    value: |position| position,
    show: |position| format!("{position:.2}"),
    unit: |_| 1.0,
};
const FM_FINE: Law = Law::semitones(fm_fine_semitones);
const COMB_TUNING: Law = Law::semitones(comb_tuning_semitones);
const WAVETABLE_DETUNE: Law = Law {
    value: wavetable_detune_cents,
    show: |cents| format!("{cents:.1} ct"),
    unit: |_| 1.0,
};

impl Law {
    const fn semitones(value: fn(f32) -> f32) -> Self {
        Self {
            value,
            show: |semitones| format!("{semitones:+.2} st"),
            unit: |unit| if unit == "ct" { 0.01 } else { 1.0 },
        }
    }

    const fn seconds(value: fn(f32) -> f32) -> Self {
        Self {
            value,
            show: |seconds| {
                if seconds < 1.0 {
                    format!("{:.0} ms", 1_000.0 * seconds)
                } else {
                    format!("{seconds:.2} s")
                }
            },
            unit: |unit| if unit == "ms" { 0.001 } else { 1.0 },
        }
    }

    /// The position of the knob, between `min` and `max`, that comes nearest to
    /// what `text` says.
    fn parse(&self, text: &str, [min, max]: [f32; 2]) -> Option<f32> {
        let text = text.trim();
        let number = text.trim_end_matches(|c: char| c.is_alphabetic() || c == ' ');
        let value = number.parse::<f32>().ok()? * (self.unit)(text[number.len()..].trim());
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

fn law_knob(
    ui: &mut egui::Ui,
    id: ParamId,
    label: &str,
    law: &Law,
    patch: &mut Patch,
    control: &EngineControl,
) {
    let spec = id.spec();
    let mut value = patch.param(id);
    if knob_custom(
        ui,
        &|| label.to_owned(),
        &|position| (law.show)((law.value)(position)),
        &|text, _| law.parse(text, [spec.min, spec.max]),
        &mut value,
        spec.min..=spec.max,
        Patch::default().param(id),
        egui::Id::new(("chimera_knob", id)),
    ) {
        send(id, value, patch, control);
    }
}

fn choice_list(ui: &mut egui::Ui, id: ParamId, patch: &mut Patch, control: &EngineControl) {
    let ParamKind::Choice { count, label } = id.spec().kind else {
        return;
    };
    let current = patch.param(id) as usize;
    egui::ComboBox::from_id_salt(("chimera_choice", id))
        .width(110.0)
        .selected_text(label(current))
        .show_ui(ui, |ui| {
            for choice in 0..count {
                if ui
                    .selectable_label(choice == current, label(choice))
                    .clicked()
                {
                    send(id, choice as f32, patch, control);
                }
            }
        });
}

fn toggle(ui: &mut egui::Ui, id: ParamId, label: &str, patch: &mut Patch, control: &EngineControl) {
    let on = patch.param(id) > 0.0;
    if framed_selectable(ui, on, label)
        .on_hover_text(id.spec().description)
        .clicked()
    {
        send(id, f32::from(u8::from(!on)), patch, control);
    }
}

fn send(id: ParamId, value: f32, patch: &mut Patch, control: &EngineControl) {
    patch.set_param(id, value);
    control.set_param(id, value);
}

/// A knob and, under it, the controller that turns it.
fn mapped_knob(
    ui: &mut egui::Ui,
    id: ParamId,
    patch: &mut Patch,
    control: &EngineControl,
    midi: &MidiState,
) {
    param_knob(ui, id, patch, control);
    controller_label(ui, id, midi);
}

/// The controller that turns `id`; a click waits for another.
fn controller_label(ui: &mut egui::Ui, id: ParamId, midi: &MidiState) {
    let learning = midi.learning();
    let text = match midi.map().controller(id) {
        _ if learning == Some(id) => "turn…".to_owned(),
        Some(cc) => format!("CC {cc}"),
        None => "no CC".to_owned(),
    };
    if ui
        .selectable_label(learning == Some(id), text)
        .on_hover_text("Click, then turn a knob of your controller")
        .clicked()
    {
        midi.learn((learning != Some(id)).then_some(id));
    }
}

fn choice_buttons(ui: &mut egui::Ui, id: ParamId, patch: &mut Patch, control: &EngineControl) {
    let ParamKind::Choice { count, label } = id.spec().kind else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        for choice in 0..count {
            let value = choice as f32;
            if framed_selectable(ui, patch.param(id) == value, label(choice)).clicked() {
                send(id, value, patch, control);
            }
        }
    });
}

fn param_knob(ui: &mut egui::Ui, id: ParamId, patch: &mut Patch, control: &EngineControl) {
    let spec = id.spec();
    let mut value = patch.param(id);
    // The column or row already says which it is.
    let label = match id {
        ParamId::ExciterLevel | ParamId::ResonatorLevel => "Level",
        ParamId::EnvelopeSustain => "Sustain",
        ParamId::DelayMix | ParamId::ReverbMix => "Mix",
        ParamId::DelayFeedback => "Feedback",
        ParamId::DelayTone | ParamId::ReverbTone => "Tone",
        _ => spec.label,
    };
    if knob(
        ui,
        label,
        &mut value,
        spec.min..=spec.max,
        Patch::default().param(id),
        0.0,
        egui::Id::new(("chimera_knob", id)),
    ) {
        send(id, value, patch, control);
    }
}

#[cfg(test)]
mod tests {
    use synth_chimera::{
        ArpMode, ClockDivision, DelaySync, ExciterEngine, LfoSyncDivision, LfoWaveform,
        ModDestination, ModSource, ResonatorEngine,
    };

    use super::*;
    use crate::{
        engine::{EngineAudio, create_engine_bridge},
        midi::CcMap,
    };

    /// What the default window leaves the panel beside the meters.
    const SCREEN: egui::Vec2 = egui::vec2(768.0, 400.0);

    /// The panel, driven frame by frame, with an engine at the other end.
    struct Panel {
        ctx: egui::Context,
        patch: Patch,
        control: EngineControl,
        audio: EngineAudio,
        midi: MidiState,
        engine: synth_chimera::SynthEngine<Vec<f32>>,
        texts: Vec<(String, egui::Pos2)>,
        time: f64,
        /// The tempo of the MIDI clock, if it is followed.
        followed_bpm: Option<f32>,
        clock_source: Option<String>,
        inputs: Vec<MidiInputEntry>,
        screen: egui::Vec2,
    }

    impl Panel {
        fn new() -> Self {
            let (audio, bridge) = create_engine_bridge();
            let memory = vec![0.0; synth_chimera::delay_memory_len(48_000.0)];
            let mut panel = Self {
                ctx: egui::Context::default(),
                patch: Patch::default(),
                midi: MidiState::new(bridge.control.clone(), CcMap::default()),
                control: bridge.control,
                audio,
                engine: synth_chimera::SynthEngine::new(48_000.0, memory).unwrap(),
                texts: Vec::new(),
                time: 0.0,
                followed_bpm: None,
                clock_source: None,
                inputs: vec![MidiInputEntry::new("Drum machine")],
                screen: SCREEN,
            };
            panel.frame(Vec::new());
            panel
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.35;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let output = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let mut clock = Clock {
                        followed_bpm: self.followed_bpm,
                        source: self.clock_source.take(),
                        inputs: &self.inputs,
                    };
                    show(ui, &mut self.patch, &self.control, &self.midi, &mut clock);
                    self.clock_source = clock.source;
                });
            });
            self.texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some((
                        text.galley.text().to_owned(),
                        text.visual_bounding_rect().center(),
                    )),
                    _ => None,
                })
                .collect();
            while let Ok(message) = self.audio.control.pop() {
                self.engine.handle_control(message);
            }
        }

        fn click(&mut self, text: &str) {
            let at = self.find(text, 0);
            self.drag(at, egui::Vec2::ZERO);
        }

        /// Where `text` is drawn; `nth` counts from the left.
        fn find(&self, text: &str, nth: usize) -> egui::Pos2 {
            let mut found: Vec<_> = self
                .texts
                .iter()
                .filter(|(shown, _)| shown == text)
                .map(|(_, pos)| *pos)
                .collect();
            found.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert!(nth < found.len(), "{text:?} not among {:?}", self.texts);
            found[nth]
        }

        fn drag(&mut self, from: egui::Pos2, by: egui::Vec2) {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![egui::Event::PointerMoved(from + by)]);
            self.frame(vec![button(from + by, false)]);
            self.frame(Vec::new());
        }
    }

    #[test]
    fn every_knob_reaches_the_engine() {
        let knobs = [
            ("Colour", 0),
            ("Shape", 0),
            ("Contour", 0),
            ("Level", 0),
            ("Structure", 0),
            ("Brightness", 0),
            ("Damping", 0),
            ("Level", 1),
            ("Glide", 0),
            ("Damper", 0),
        ];
        for (id, (label, nth)) in KNOBS.into_iter().zip(knobs) {
            let mut panel = Panel::new();
            // The knob sits above its label.
            let knob = panel.find(label, nth) - egui::vec2(0.0, 20.0);
            let before = panel.patch;
            // Whichever end it starts at, one of the two directions moves it.
            panel.drag(knob, egui::vec2(0.0, 40.0));
            if panel.patch == before {
                panel.drag(knob, egui::vec2(0.0, -40.0));
            }

            assert_ne!(panel.patch.param(id), before.param(id), "{id:?}");
            assert_eq!(panel.engine.patch(), &panel.patch, "{id:?}");
            for other in ParamId::ALL.into_iter().filter(|other| *other != id) {
                assert_eq!(panel.patch.param(other), before.param(other), "{id:?}");
            }
        }
    }

    /// Six exciters are wider than their column in a narrow window.
    #[test]
    fn a_narrow_window_keeps_every_exciter_in_its_column() {
        for width in [520.0, 600.0, SCREEN.x] {
            let mut panel = Panel::new();
            panel.screen.x = width;
            panel.frame(Vec::new());
            panel.frame(Vec::new());
            let resonator = panel.find("Resonator", 0).x - 20.0;
            for engine in ExciterEngine::ALL {
                let at = panel.find(engine.name(), 0);
                assert!(at.x < resonator, "{engine:?} at {width}: {at:?}");
                panel.drag(at, egui::Vec2::ZERO);
                assert_eq!(panel.engine.patch().exciter.engine, engine);
            }
        }
    }

    #[test]
    fn a_narrow_window_shows_every_resonator() {
        for width in [520.0, 600.0, SCREEN.x] {
            let mut panel = Panel::new();
            panel.screen.x = width;
            panel.frame(Vec::new());
            panel.frame(Vec::new());
            for engine in ResonatorEngine::ALL {
                let at = panel.find(engine.name(), 0);
                assert!(at.x < width, "{engine:?} at {width}: {at:?}");
                panel.drag(at, egui::Vec2::ZERO);
                assert_eq!(panel.engine.patch().resonator.engine, engine);
            }
        }
    }

    #[test]
    fn the_modulation_reaches_the_engine() {
        let mut panel = Panel::new();
        panel.screen.y = 1_000.0;
        panel.click("Modulation");
        // It unfolds over some frames.
        for _ in 0..4 {
            panel.frame(Vec::new());
        }

        for (id, label) in [(ParamId::LfoRate, "Rate")]
            .into_iter()
            .chain(ENVELOPE_KNOBS)
        {
            // The knob sits above its label.
            let knob = panel.find(label, 0) - egui::vec2(0.0, 20.0);
            let before = panel.patch.param(id);
            panel.drag(knob, egui::vec2(0.0, 40.0));
            if panel.patch.param(id) == before {
                panel.drag(knob, egui::vec2(0.0, -40.0));
            }
            assert_ne!(panel.patch.param(id), before, "{id:?}");
            assert_eq!(panel.engine.patch(), &panel.patch, "{id:?}");
        }

        panel.click("Square");
        panel.click("Retrigger");
        assert_eq!(panel.engine.patch().lfo.wave, LfoWaveform::Square);
        assert!(!panel.engine.patch().lfo.key_sync);

        // The list of the first route, then one of its lines.
        panel.click("Off");
        panel.click("Mod Wheel");
        // The first "Colour" is the knob; then the routes, from the top.
        let destination = panel.find("Colour", 1);
        panel.drag(destination, egui::Vec2::ZERO);
        panel.click("Pitch");
        // The number beside the first amount slider, right of those of Glide
        // and Structure.
        let amount = panel.find("0.00", 2);
        panel.drag(amount, egui::vec2(40.0, 0.0));
        let slot = panel.engine.patch().modulation[0];
        assert_eq!(slot.source, ModSource::ModWheel);
        assert_eq!(slot.destination, ModDestination::Pitch);
        assert!(slot.amount > 0.0, "{}", slot.amount);
        assert_eq!(panel.engine.patch(), &panel.patch);
    }

    /// Opens a folded section on a window tall enough for it.
    fn open(panel: &mut Panel, section: &str) {
        panel.screen.y = 1_000.0;
        panel.frame(Vec::new());
        panel.click(section);
        // It unfolds over some frames.
        for _ in 0..4 {
            panel.frame(Vec::new());
        }
    }

    #[test]
    fn the_arpeggiator_reaches_the_engine() {
        let mut panel = Panel::new();
        panel.click("Arp");
        assert!(panel.engine.patch().arp.enabled);

        open(&mut panel, "Arpeggiator");
        for name in ["Up-Down", "Hold", "Relatch"] {
            panel.click(name);
        }
        panel.click("1 Oct");
        panel.click("3 Oct");
        panel.click("1x");
        panel.click("2x");
        let arp = panel.engine.patch().arp;
        assert_eq!(arp.mode, ArpMode::UpDown);
        assert_eq!((arp.range, arp.repeats), (3, 2));
        assert!(arp.hold && arp.relatch);
        assert_eq!(panel.engine.patch(), &panel.patch);
    }

    #[test]
    fn the_clock_reaches_the_engine() {
        let mut panel = Panel::new();
        panel.screen.y = 1_000.0;
        panel.frame(Vec::new());
        panel.click("1/8");
        panel.click("1/16");
        assert_eq!(panel.engine.patch().clock.divide, ClockDivision::Sixteenth);

        let bpm = panel.find("120", 0);
        panel.drag(bpm, egui::vec2(40.0, 0.0));
        assert!(panel.engine.patch().clock.bpm > 120.0);
        assert_eq!(panel.engine.patch(), &panel.patch);

        panel.click("Internal");
        panel.click("MIDI: Drum machine");
        assert_eq!(panel.clock_source.as_deref(), Some("Drum machine"));
        panel.click("MIDI: Drum machine");
        panel.click("Internal");
        assert_eq!(panel.clock_source, None);
    }

    #[test]
    fn the_lfo_can_follow_the_clock() {
        let mut panel = Panel::new();
        open(&mut panel, "Modulation");
        // Off, its length cannot be chosen.
        panel.click("1 Step");
        panel.click("Clock Sync");
        assert!(panel.engine.patch().lfo.clock_sync);
        // A step is an eighth at 120 BPM.
        panel.find("= 0.5 beats, 4.00 Hz", 0);
        panel.click("1 Step");
        panel.click("2 Steps");
        let division = LfoSyncDivision::Steps2;
        assert_eq!(panel.engine.patch().lfo.sync_division, division);
        assert_eq!(panel.engine.patch(), &panel.patch);
        panel.find("= 1 beat, 2.00 Hz", 0);

        // Its rate is out of use, and a followed clock sets its speed.
        let rate = panel.patch.lfo.rate;
        let knob = panel.find("Rate", 0) - egui::vec2(0.0, 20.0);
        panel.drag(knob, egui::vec2(0.0, 40.0));
        assert_eq!(panel.patch.lfo.rate, rate);
        panel.followed_bpm = Some(90.0);
        panel.frame(Vec::new());
        panel.find("= 1 beat, 1.50 Hz", 0);
    }

    /// The tempo of a followed MIDI clock shows and cannot be dragged.
    #[test]
    fn a_followed_clock_holds_the_tempo() {
        let mut panel = Panel::new();
        panel.followed_bpm = Some(97.0);
        panel.frame(Vec::new());
        let bpm = panel.find("97", 0);
        panel.drag(bpm, egui::vec2(40.0, 0.0));
        assert_eq!(panel.patch.clock.bpm, 120.0);
    }

    #[test]
    fn the_effects_reach_the_engine() {
        let mut panel = Panel::new();
        open(&mut panel, "Effects");
        let knobs = [
            (ParamId::DelayMix, "Mix", 0),
            (ParamId::DelayTime, "Time", 0),
            (ParamId::DelayFeedback, "Feedback", 0),
            (ParamId::DelayTone, "Tone", 1),
            (ParamId::ReverbMix, "Mix", 1),
            (ParamId::ReverbDecay, "Decay", 0),
            (ParamId::ReverbTone, "Tone", 0),
        ];
        // The reverb's row is under the delay's and has fewer columns, so its
        // Tone lies left of the delay's, and its Mix right of it.
        for (id, label, nth) in knobs {
            turn(&mut panel, id, label, nth);
        }
        panel.click("Off");
        panel.click("1/4");
        assert_eq!(panel.engine.patch().delay.sync, DelaySync::Quarter);
        assert_eq!(panel.engine.patch(), &panel.patch);
    }

    /// Drags the knob above the `nth` `label` and checks that it moved `id`.
    fn turn(panel: &mut Panel, id: ParamId, label: &str, nth: usize) {
        let knob = panel.find(label, nth) - egui::vec2(0.0, 20.0);
        let before = panel.patch.param(id);
        panel.drag(knob, egui::vec2(0.0, 40.0));
        if panel.patch.param(id) == before {
            panel.drag(knob, egui::vec2(0.0, -40.0));
        }
        assert_ne!(panel.patch.param(id), before, "{id:?}");
        assert_eq!(panel.engine.patch(), &panel.patch, "{id:?}");
    }

    #[test]
    fn the_settings_of_every_engine_reach_the_engine() {
        let exciters = ExciterEngine::ALL.map(|engine| (engine, ResonatorEngine::Dry));
        let resonators = ResonatorEngine::ALL.map(|engine| (ExciterEngine::Saw, engine));
        for (exciter, resonator) in exciters.into_iter().chain(resonators) {
            let mut panel = Panel::new();
            open(&mut panel, "More");
            panel.click(exciter.name());
            panel.click(resonator.name());
            panel.frame(Vec::new());
            let settings = exciter
                .settings()
                .iter()
                .map(|id| (*id, exciter.name()))
                .chain(
                    resonator
                        .settings()
                        .iter()
                        .map(|id| (*id, resonator.name())),
                );
            let mut left = 0.0;
            for (id, engine) in settings {
                let label = id.spec().label.strip_prefix(engine).unwrap().trim();
                let at = panel.find(label, 0);
                assert!(at.x > left && at.x < SCREEN.x, "{id:?} at {at:?}");
                left = at.x;
                if let ParamKind::Choice { label, .. } = id.spec().kind {
                    panel.click(label(0));
                    panel.click(label(1));
                    assert_eq!(panel.engine.patch().param(id), 1.0, "{id:?}");
                } else {
                    turn(&mut panel, id, label, 0);
                }
            }
            if resonator == ResonatorEngine::Dry {
                panel.find("No settings of its own", 0);
            }
        }
    }

    #[test]
    fn a_setting_of_an_engine_learns_a_controller() {
        let mut panel = Panel::new();
        open(&mut panel, "More");
        panel.click("Tube");
        panel.frame(Vec::new());
        // Noise has one setting, on the left; the two of the tube follow.
        let reed = panel.find("no CC", 2);
        panel.drag(reed, egui::Vec2::ZERO);
        assert_eq!(panel.midi.learning(), Some(ParamId::TubeReed));
        panel.midi.learn(None);

        // A choice does too.
        panel.click("Filter");
        panel.frame(Vec::new());
        panel.drag(panel.find("no CC", 1), egui::Vec2::ZERO);
        assert_eq!(panel.midi.learning(), Some(ParamId::FilterMode));
    }

    /// Else the next controller would move from its knob to a setting out of view.
    #[test]
    fn a_setting_that_goes_out_of_view_no_longer_learns() {
        for leave in ["Comb", "More"] {
            let mut panel = Panel::new();
            open(&mut panel, "More");
            panel.click("Tube");
            panel.frame(Vec::new());
            panel.drag(panel.find("no CC", 2), egui::Vec2::ZERO);
            assert_eq!(panel.midi.learning(), Some(ParamId::TubeReed));
            panel.click(leave);
            // It folds over some frames.
            for _ in 0..4 {
                panel.frame(Vec::new());
            }
            assert_eq!(panel.midi.learning(), None, "{leave}");
        }

        // A knob is always in view.
        let mut panel = Panel::new();
        panel.midi.learn(Some(ParamId::ResonatorDamping));
        panel.click("Comb");
        assert_eq!(panel.midi.learning(), Some(ParamId::ResonatorDamping));
    }

    #[test]
    fn a_typed_time_or_rate_finds_its_place_on_the_knob() {
        for (law, text, value) in [
            (&LFO_RATE, "5 Hz", 5.0),
            (&LFO_RATE, "0.5", 0.5),
            (&ENVELOPE_TIME, "250 ms", 0.25),
            (&ENVELOPE_TIME, "2 s", 2.0),
        ] {
            let position = law.parse(text, [0.0, 1.0]).unwrap();
            assert!(((law.value)(position) / value - 1.0).abs() < 1e-4, "{text}");
        }
        assert_eq!(ENVELOPE_TIME.parse("soon", [0.0, 1.0]), None);
        assert_eq!(LFO_RATE.parse("-1", [0.0, 1.0]), None);
        for (text, semitones) in [("-3 st", -3.0), ("50 ct", 0.5), ("0", 0.0), ("40", 12.0)] {
            let position = COMB_TUNING.parse(text, [-1.0, 1.0]).unwrap();
            let found = comb_tuning_semitones(position);
            assert!((found - semitones).abs() < 1e-3, "{text}: {found}");
        }
    }

    #[test]
    fn the_selectors_reach_the_engine() {
        let mut panel = Panel::new();
        for name in ["Saw", "Modal"] {
            let at = panel.find(name, 0);
            panel.drag(at, egui::Vec2::ZERO);
        }

        assert_eq!(panel.engine.patch().exciter.engine, ExciterEngine::Saw);
        assert_eq!(
            panel.engine.patch().resonator.engine,
            ResonatorEngine::Modal
        );
        for (name, engine) in [
            ("Mallet", ExciterEngine::Mallet),
            ("FM", ExciterEngine::Fm),
            ("Wavetable", ExciterEngine::Wavetable),
            ("Additive", ExciterEngine::Additive),
        ] {
            let at = panel.find(name, 0);
            panel.drag(at, egui::Vec2::ZERO);
            assert_eq!(panel.engine.patch().exciter.engine, engine);
        }

        let legato = panel.find("Legato", 0);
        panel.drag(legato, egui::Vec2::ZERO);
        assert!(panel.engine.patch().play.legato);
    }
}
