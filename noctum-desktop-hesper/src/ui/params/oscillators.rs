use std::ops::RangeInclusive;

use eframe::egui;

use noctum_core::{KeyMode, MeasuredBankId, dsp::BandlimitingMethod};
use noctum_desktop_core::{
    layout::{CONTROL_CELL_H, control_cell, fixed_panel_scroll, strong_label},
    widgets::units::{format_seconds_display, parse_seconds_text},
};
use noctum_hesper::instrument::{
    GlideMode, HesperParam, LayerPatch, OscParam, OscSlot, ParamId, SourceEngineKind,
    UNISON_DETUNE_MAX_CENTS, UnisonMode, VoiceParam, glide_seconds,
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::apply_param,
        widgets::{
            framed_selectable_sized, linked_param_knob_f32_custom, param_knob_f32,
            param_knob_f32_custom, param_knob_f32_offset, param_knob_note, param_knob_shape_mod,
            param_toggle_sized,
        },
    },
};

const OSC_GRID_WIDTH: f32 = 840.0;
const WAVE_CELL_W: f32 = 112.0;
const WAVE_BUTTON_SIZE: egui::Vec2 = egui::vec2(56.0, 22.0);
const COMBO_COLUMN_W: f32 = 80.0;
const COMBO_CONTROL_W: f32 = 78.0;
const COMBO_BUTTON_SIZE: egui::Vec2 = egui::vec2(COMBO_CONTROL_W, 22.0);
const GLIDE_COLUMN_W: f32 = 98.0;
const GLIDE_CONTROL_W: f32 = 96.0;
const GLIDE_BUTTON_SIZE: egui::Vec2 = egui::vec2(GLIDE_CONTROL_W, 22.0);
const GLIDE_CELL_H: f32 = 64.0;
const UNISON_COLUMN_W: f32 = 90.0;
const UNISON_CONTROL_W: f32 = 88.0;
const UNISON_BUTTON_SIZE: egui::Vec2 = egui::vec2(UNISON_CONTROL_W, 22.0);
const UNISON_CELL_H: f32 = 80.0;
/// Detune knob travel in cents: the whole range the engine and Rev2 NRPN accept.
const UNISON_DETUNE_RANGE: RangeInclusive<f32> = 0.0..=UNISON_DETUNE_MAX_CENTS;

pub(crate) fn oscillators_module(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "oscillators_grid_scroll", OSC_GRID_WIDTH, |ui| {
        egui::Grid::new("oscillators_grid")
            .num_columns(12)
            .spacing(egui::vec2(8.0, 10.0))
            .show(ui, |ui| {
                strong_label(ui, "OSC 1");
                control_cell(ui, |ui| {
                    if layer.osc1.keyboard_on {
                        param_knob_f32_offset(
                            ui,
                            "Freq",
                            &mut layer.osc1.frequency,
                            0.0..=120.0,
                            24.0,
                            24.0,
                            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
                            engine,
                        );
                    } else {
                        param_knob_note(
                            ui,
                            "Freq",
                            &mut layer.osc1.frequency,
                            0.0..=120.0,
                            24.0,
                            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
                            engine,
                        );
                    }
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Fine",
                        &mut layer.osc1.fine_tune,
                        -50.0..=50.0,
                        0.0,
                        ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_shape_mod(
                        ui,
                        &mut layer.osc1.shape_mod,
                        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    let mode = layer.glide_mode;
                    param_knob_f32_custom(
                        ui,
                        || {
                            if mode.is_fixed_time() {
                                "Time".into()
                            } else {
                                "Rate".into()
                            }
                        },
                        format_glide_display,
                        parse_glide_text,
                        &mut layer.osc1.glide,
                        0.0..=1.0,
                        0.0,
                        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
                        engine,
                    );
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(32.0, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.vertical(|ui| {
                            param_toggle_sized(
                                ui,
                                WAVE_BUTTON_SIZE,
                                "On",
                                &mut layer.osc1.enabled,
                                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
                                engine,
                            );
                            param_toggle_sized(
                                ui,
                                WAVE_BUTTON_SIZE,
                                "Key",
                                &mut layer.osc1.keyboard_on,
                                ParamId::hesper_osc(OscSlot::Osc1, OscParam::KeyTrack),
                                engine,
                            );
                            param_toggle_sized(
                                ui,
                                WAVE_BUTTON_SIZE,
                                "Reset",
                                &mut layer.osc1.note_reset,
                                ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset),
                                engine,
                            );
                        });
                    },
                );
                wave_selector_cell(
                    ui,
                    &mut layer.osc1.waveform,
                    &mut layer.osc1.enabled,
                    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
                    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
                    engine,
                );
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Sub",
                        &mut layer.sub_osc_level,
                        0.0..=1.0,
                        0.0,
                        ParamId::hesper(HesperParam::SubLevel),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Noise",
                        &mut layer.noise_level,
                        0.0..=1.0,
                        0.0,
                        ParamId::hesper(HesperParam::NoiseLevel),
                        engine,
                    );
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(UNISON_COLUMN_W, UNISON_CELL_H),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_max_width(UNISON_COLUMN_W);
                        ui.vertical(|ui| {
                            if framed_selectable_sized(
                                ui,
                                UNISON_BUTTON_SIZE,
                                layer.unison_enabled,
                                "Unison",
                            )
                            .clicked()
                            {
                                let captured = (layer.unison_mode == UnisonMode::Chord)
                                    .then(|| engine.capture_unison_chord())
                                    .flatten();
                                if let Some(chord) = captured {
                                    layer.unison_chord = chord;
                                    layer.unison_enabled = true;
                                    engine.set_unison_chord(chord);
                                    apply_param(
                                        layer,
                                        engine,
                                        ParamId::Voice(VoiceParam::UnisonEnabled),
                                        1.0,
                                    );
                                } else {
                                    layer.unison_enabled = !layer.unison_enabled;
                                    apply_param(
                                        layer,
                                        engine,
                                        ParamId::Voice(VoiceParam::UnisonEnabled),
                                        f32::from(layer.unison_enabled),
                                    );
                                }
                            }
                            ui.add_space(4.0);
                            egui::ComboBox::from_id_salt("unison_mode")
                                .width(UNISON_CONTROL_W)
                                .truncate()
                                .selected_text(layer.unison_mode.name())
                                .show_ui(ui, |ui| {
                                    for mode in UnisonMode::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut layer.unison_mode,
                                                mode,
                                                mode.name(),
                                            )
                                            .clicked()
                                        {
                                            apply_param(
                                                layer,
                                                engine,
                                                ParamId::Voice(VoiceParam::UnisonMode),
                                                mode.index() as f32,
                                            );
                                            ui.close();
                                        }
                                    }
                                });
                            ui.add_space(4.0);
                            egui::ComboBox::from_id_salt("key_mode")
                                .width(UNISON_CONTROL_W)
                                .truncate()
                                .selected_text(layer.key_mode.name())
                                .show_ui(ui, |ui| {
                                    for mode in KeyMode::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut layer.key_mode,
                                                mode,
                                                mode.name(),
                                            )
                                            .clicked()
                                        {
                                            apply_param(
                                                layer,
                                                engine,
                                                ParamId::Voice(VoiceParam::KeyMode),
                                                mode.index() as f32,
                                            );
                                            ui.close();
                                        }
                                    }
                                });
                        });
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(GLIDE_COLUMN_W, GLIDE_CELL_H),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_max_width(GLIDE_COLUMN_W);
                        ui.vertical(|ui| {
                            param_toggle_sized(
                                ui,
                                GLIDE_BUTTON_SIZE,
                                "Glide",
                                &mut layer.glide_enabled,
                                ParamId::Voice(VoiceParam::GlideEnabled),
                                engine,
                            );
                            ui.add_space(4.0);
                            egui::ComboBox::from_id_salt("glide_mode")
                                .width(GLIDE_CONTROL_W)
                                .truncate()
                                .selected_text(layer.glide_mode.name())
                                .show_ui(ui, |ui| {
                                    for mode in GlideMode::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut layer.glide_mode,
                                                mode,
                                                mode.name(),
                                            )
                                            .clicked()
                                        {
                                            apply_param(
                                                layer,
                                                engine,
                                                ParamId::Voice(VoiceParam::GlideMode),
                                                mode.index() as f32,
                                            );
                                            ui.close();
                                        }
                                    }
                                });
                        });
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(COMBO_COLUMN_W, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        param_toggle_sized(
                            ui,
                            COMBO_BUTTON_SIZE,
                            "Sync",
                            &mut layer.hard_sync,
                            ParamId::hesper(HesperParam::HardSync),
                            engine,
                        );
                    },
                );
                ui.end_row();

                strong_label(ui, "OSC 2");
                control_cell(ui, |ui| {
                    if layer.osc2.keyboard_on {
                        param_knob_f32_offset(
                            ui,
                            "Freq",
                            &mut layer.osc2.frequency,
                            0.0..=120.0,
                            24.0,
                            24.0,
                            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
                            engine,
                        );
                    } else {
                        param_knob_note(
                            ui,
                            "Freq",
                            &mut layer.osc2.frequency,
                            0.0..=120.0,
                            24.0,
                            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
                            engine,
                        );
                    }
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Fine",
                        &mut layer.osc2.fine_tune,
                        -50.0..=50.0,
                        0.0,
                        ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_shape_mod(
                        ui,
                        &mut layer.osc2.shape_mod,
                        ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    let mode = layer.glide_mode;
                    param_knob_f32_custom(
                        ui,
                        || {
                            if mode.is_fixed_time() {
                                "Time".into()
                            } else {
                                "Rate".into()
                            }
                        },
                        format_glide_display,
                        parse_glide_text,
                        &mut layer.osc2.glide,
                        0.0..=1.0,
                        0.0,
                        ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
                        engine,
                    );
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(32.0, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.vertical(|ui| {
                            param_toggle_sized(
                                ui,
                                WAVE_BUTTON_SIZE,
                                "On",
                                &mut layer.osc2.enabled,
                                ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
                                engine,
                            );
                            param_toggle_sized(
                                ui,
                                WAVE_BUTTON_SIZE,
                                "Key",
                                &mut layer.osc2.keyboard_on,
                                ParamId::hesper_osc(OscSlot::Osc2, OscParam::KeyTrack),
                                engine,
                            );
                            param_toggle_sized(
                                ui,
                                WAVE_BUTTON_SIZE,
                                "Reset",
                                &mut layer.osc2.note_reset,
                                ParamId::hesper_osc(OscSlot::Osc2, OscParam::NoteReset),
                                engine,
                            );
                        });
                    },
                );
                wave_selector_cell(
                    ui,
                    &mut layer.osc2.waveform,
                    &mut layer.osc2.enabled,
                    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
                    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
                    engine,
                );
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Mix",
                        &mut layer.osc_mix,
                        0.0..=1.0,
                        0.0,
                        ParamId::hesper(HesperParam::Mix),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Slop",
                        &mut layer.osc_slop,
                        0.0..=1.0,
                        0.0,
                        ParamId::hesper(HesperParam::Slop),
                        engine,
                    );
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(UNISON_COLUMN_W, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        param_knob_f32_custom(
                            ui,
                            || "Detune".into(),
                            format_cents_display,
                            parse_cents_text,
                            &mut layer.unison_detune,
                            UNISON_DETUNE_RANGE,
                            0.0,
                            ParamId::Voice(VoiceParam::UnisonDetune),
                            engine,
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(GLIDE_COLUMN_W, GLIDE_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        linked_glide_knob(ui, layer, engine);
                    },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(COMBO_COLUMN_W, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Min),
                    |_| {},
                );
                ui.end_row();
            });
    });
}

pub(crate) fn source_engine_combo(
    ui: &mut egui::Ui,
    selected: &mut SourceEngineKind,
    blep_method: &mut BandlimitingMethod,
    measured_bank: &mut MeasuredBankId,
    engine: &SynthEngineControl,
) {
    egui::ComboBox::from_id_salt("source_engine")
        .selected_text(selected.selection_name(*blep_method, *measured_bank))
        .show_ui(ui, |ui| {
            for &(_, candidate) in SourceEngineKind::ALL {
                for &method in candidate.blep_methods() {
                    if ui
                        .selectable_label(
                            *selected == candidate && *blep_method == method,
                            candidate.selection_name(method, *measured_bank),
                        )
                        .clicked()
                    {
                        *selected = candidate;
                        *blep_method = method;
                        engine.set_source_engine(candidate);
                        engine.set_blep_method(method);
                        ui.close();
                    }
                }
                for &(_, bank) in candidate.measured_banks() {
                    if ui
                        .selectable_label(
                            *selected == candidate && *measured_bank == bank,
                            candidate.selection_name(*blep_method, bank),
                        )
                        .clicked()
                    {
                        *selected = candidate;
                        *measured_bank = bank;
                        engine.set_measured_bank(bank);
                        engine.set_source_engine(candidate);
                        ui.close();
                    }
                }
                if candidate.blep_methods().is_empty()
                    && candidate.measured_banks().is_empty()
                    && ui
                        .selectable_label(*selected == candidate, candidate.name())
                        .clicked()
                {
                    *selected = candidate;
                    engine.set_source_engine(candidate);
                    ui.close();
                }
            }
        });
}

fn wave_selector_cell(
    ui: &mut egui::Ui,
    waveform: &mut u8,
    enabled: &mut bool,
    waveform_param: ParamId,
    enabled_param: ParamId,
    engine: &SynthEngineControl,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(WAVE_CELL_W, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            egui::Grid::new(ui.unique_id().with("wave_selector"))
                .num_columns(2)
                .spacing(egui::vec2(4.0, 4.0))
                .show(ui, |ui| {
                    for (index, name) in ["Saw", "Saw+Tri", "Triangle", "Pulse"].iter().enumerate()
                    {
                        if framed_selectable_sized(
                            ui,
                            WAVE_BUTTON_SIZE,
                            *waveform as usize == index,
                            *name,
                        )
                        .clicked()
                        {
                            *waveform = index as u8;
                            *enabled = true;
                            engine.set_param(enabled_param, 1.0);
                            engine.set_param(waveform_param, index as f32);
                        }
                        if index % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        },
    );
}

fn linked_glide_knob(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
    let mode = layer.glide_mode;
    let mut glide = (layer.osc1.glide + layer.osc2.glide) * 0.5;
    if linked_param_knob_f32_custom(
        ui,
        || {
            if mode.is_fixed_time() {
                "Time".into()
            } else {
                "Rate".into()
            }
        },
        format_glide_display,
        parse_glide_text,
        &mut glide,
        0.0..=1.0,
        0.0,
        [
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
        ],
        engine,
    ) {
        layer.osc1.glide = glide;
        layer.osc2.glide = glide;
    }
}

fn format_glide_display(amount: f32) -> String {
    format_seconds_display(glide_seconds(amount))
}

/// The glide amount whose time is the typed one. `glide_seconds` only rises, so
/// bisection finds it.
fn parse_glide_text(text: &str, amount: f32) -> Option<f32> {
    let seconds = parse_seconds_text(text, glide_seconds(amount))?;
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..32 {
        let middle = (low + high) * 0.5;
        if glide_seconds(middle) < seconds {
            low = middle;
        } else {
            high = middle;
        }
    }
    Some(high)
}

fn parse_cents_text(text: &str, _cents: f32) -> Option<f32> {
    text.trim().trim_end_matches("cents").trim().parse().ok()
}

fn format_cents_display(cents: f32) -> String {
    format!("{cents:.1}\u{a0}cents")
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::{midi::ControllerEncoder, units::NRPN_RADIX};

    use super::*;

    #[test]
    fn unison_detune_knob_spans_the_range_the_patch_accepts() {
        let (min, max) = UNISON_DETUNE_RANGE.into_inner();
        let mut layer = LayerPatch::default();

        for (sent, stored) in [(min, min), (max, max), (min - 1.0, min), (max + 1.0, max)] {
            layer.set_param(ParamId::Voice(VoiceParam::UnisonDetune), sent);
            assert_eq!(layer.unison_detune, stored, "set_param({sent})");
        }
    }

    #[test]
    fn unison_detune_knob_reaches_the_rev2_nrpn_extremes() {
        let (min, max) = UNISON_DETUNE_RANGE.into_inner();

        assert_eq!(rev2_unison_detune_raw(min), 0);
        assert_eq!(rev2_unison_detune_raw(max), 16);
    }

    #[test]
    fn format_cents_display_shows_tenths_with_the_unit() {
        assert_eq!(format_cents_display(0.0), "0.0\u{a0}cents");
        assert_eq!(format_cents_display(5.25), "5.2\u{a0}cents");
        assert_eq!(format_cents_display(16.0), "16.0\u{a0}cents");
    }

    #[test]
    fn typed_glide_and_detune_readouts_are_understood() {
        for seconds in [0.05, 0.5, 2.0] {
            let amount = parse_glide_text(&format!("{seconds} s"), 0.0).unwrap();
            let heard = glide_seconds(amount);
            assert!(
                (heard - seconds).abs() < 0.001,
                "{seconds} s gave {heard} s"
            );
        }
        assert_eq!(parse_cents_text("5.5\u{a0}cents", 0.0), Some(5.5));
    }

    /// Data-entry value of the NRPN the Rev2 encoder sends for a detune in cents.
    fn rev2_unison_detune_raw(cents: f32) -> u16 {
        let mut messages = Vec::new();
        assert!(ControllerEncoder::default().param(
            0,
            ParamId::Voice(VoiceParam::UnisonDetune),
            cents,
            |message| { messages.push(message) }
        ));
        let [_, _, data_msb, data_lsb] = messages[..] else {
            panic!("expected one four-message NRPN, got {messages:?}");
        };
        u16::from(data_msb[2]) * NRPN_RADIX + u16::from(data_lsb[2])
    }
}
