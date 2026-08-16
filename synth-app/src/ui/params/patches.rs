use eframe::egui;

use synth_core::{LayerId, Patch};

use crate::{
    engine::SynthEngineControl,
    patch_store::PatchManager,
    ui::{
        params::state::ParamsState,
        widgets::{framed_selectable, master_volume, MASTER_KNOB_SIZE, MASTER_KNOB_STROKE},
    },
};

const MODIFIED_SUFFIX: &str = " *";
const PATCH_NAME_FIELD_ID: &str = "patch_name_field";
const PATCH_LOAD_FILTER_ID: &str = "patch_load_filter";
const PATCH_LOAD_WAS_OPEN_ID: &str = "patch_load_was_open";
const PATCH_LOAD_POPUP_WIDTH: f32 = 380.0;
const PATCH_LOAD_POPUP_HEIGHT: f32 = 440.0;
const PATCH_LOAD_BANK_FILTER_ID: &str = "patch_load_bank_filter";
const PATCH_LOAD_BANK_BUTTON_SIZE: egui::Vec2 = egui::vec2(38.0, 22.0);
const PATCH_LOAD_BUTTON_WIDTH: f32 = 56.0;
const PATCH_NAME_FIELD_WIDTH: f32 = 200.0;
const PATCH_TITLE_WIDTH: f32 = 58.0;
const PATCH_RESET_LABEL: &str = "Reset";

const PLAY_PITCH_CLASSES: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const PLAY_OCTAVE_MIN: i8 = 0;
const PLAY_OCTAVE_MAX: i8 = 8;

pub(crate) fn command_row(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    analysis_open: &mut bool,
    state: &mut ParamsState,
    muted: &mut bool,
) {
    let row_height = ui
        .spacing()
        .interact_size
        .y
        .max(MASTER_KNOB_SIZE + MASTER_KNOB_STROKE * 2.0);
    const MASTER_CLUSTER_WIDTH: f32 = 220.0;

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row_height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if ui.button("Analysis").clicked() {
                *analysis_open = !*analysis_open;
            }

            ui.separator();

            let input_enabled = engine.input_enabled();
            if framed_selectable(ui, input_enabled, "Audio In")
                .on_hover_text("Toggle mixing the audio input into the output")
                .clicked()
            {
                engine.set_input_enabled(!input_enabled);
            }

            ui.separator();

            egui::ComboBox::from_id_salt("play_pitch_class")
                .selected_text(PLAY_PITCH_CLASSES[state.play_pitch_class as usize])
                .width(40.0)
                .show_ui(ui, |ui| {
                    for (index, label) in PLAY_PITCH_CLASSES.iter().enumerate() {
                        if ui
                            .selectable_label(state.play_pitch_class as usize == index, *label)
                            .clicked()
                        {
                            state.play_pitch_class = index as u8;
                            ui.close();
                        }
                    }
                });
            egui::ComboBox::from_id_salt("play_octave")
                .selected_text(state.play_octave.to_string())
                .width(36.0)
                .show_ui(ui, |ui| {
                    for octave in PLAY_OCTAVE_MIN..=PLAY_OCTAVE_MAX {
                        if ui
                            .selectable_label(state.play_octave == octave, octave.to_string())
                            .clicked()
                        {
                            state.play_octave = octave;
                            ui.close();
                        }
                    }
                });
            if ui.button("Play").clicked() {
                engine.note_on(
                    play_midi_note(state.play_pitch_class, state.play_octave),
                    0.8,
                );
            }

            if ui.button("Stop All").clicked() {
                engine.all_notes_off();
            }

            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space((ui.available_width() - MASTER_CLUSTER_WIDTH).max(0.0));
            ui.allocate_ui_with_layout(
                egui::vec2(MASTER_CLUSTER_WIDTH, row_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    let mut displayed_volume = state.master_volume;
                    let volume_before_edit = displayed_volume;
                    master_volume(ui, &mut displayed_volume, engine, !*muted);
                    if *muted {
                        if (displayed_volume - volume_before_edit).abs() > f32::EPSILON {
                            state.master_volume = displayed_volume;
                            engine.set_master_volume_audio_only(0.0);
                        }
                    } else {
                        state.master_volume = displayed_volume;
                    }

                    if framed_selectable(ui, *muted, "Mute").clicked() {
                        *muted = !*muted;
                        if *muted {
                            engine.mute_all_layers();
                        } else {
                            engine.set_output_muted(false);
                            engine.set_master_volume_audio_only(state.master_volume);
                        }
                    }
                },
            );
        },
    );
}

pub(crate) fn patch_control_bar(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    patch: &mut Patch,
    edit_layer: &mut LayerId,
    patch_mgr: &mut PatchManager,
    midi_output_port: Option<&str>,
    muted: bool,
) {
    let available_width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width((available_width - 20.0).max(0.0));
            let row_height = ui.spacing().interact_size.y;
            ui.horizontal_wrapped(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(PATCH_TITLE_WIDTH, row_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.strong("Patches");
                    },
                );
                ui.separator();

                let has_patches = !patch_mgr.patch_names.is_empty();
                let prev = ui.add_enabled(
                    has_patches,
                    egui::Button::new("◀").min_size(egui::vec2(0.0, row_height)),
                );
                if prev.clicked() {
                    patch_mgr.refresh();
                    if let Some(name) = patch_mgr.adjacent_patch_name(-1).map(str::to_string) {
                        load_patch_by_name(
                            patch_mgr,
                            engine,
                            patch,
                            edit_layer,
                            &name,
                            muted,
                        );
                    }
                }
                prev.on_hover_text("Previous patch");
                let modified = patch_mgr.is_program_modified(patch);
                ui.allocate_ui_with_layout(
                    egui::vec2(PATCH_NAME_FIELD_WIDTH + 16.0, row_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        egui::Frame::NONE
                            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                            .inner_margin(egui::Margin::symmetric(4, 0))
                            .corner_radius(2.0)
                            .show(ui, |ui| {
                                ui.set_height(row_height);
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.add_sized(
                                            [PATCH_NAME_FIELD_WIDTH, row_height],
                                            egui::TextEdit::singleline(&mut patch_mgr.save_name)
                                                .id_salt(PATCH_NAME_FIELD_ID)
                                                .frame(egui::Frame::NONE)
                                                .margin(egui::Margin::ZERO),
                                        );
                                        ui.add_visible(
                                            modified,
                                            egui::Label::new(MODIFIED_SUFFIX.trim()),
                                        );
                                    },
                                );
                            });
                    },
                );
                let next = ui.add_enabled(
                    has_patches,
                    egui::Button::new("▶").min_size(egui::vec2(0.0, row_height)),
                );
                if next.clicked() {
                    patch_mgr.refresh();
                    if let Some(name) = patch_mgr.adjacent_patch_name(1).map(str::to_string) {
                        load_patch_by_name(
                            patch_mgr,
                            engine,
                            patch,
                            edit_layer,
                            &name,
                            muted,
                        );
                    }
                }
                next.on_hover_text("Next patch");
                let was_open = ui
                    .data(|data| data.get_temp::<bool>(egui::Id::new(PATCH_LOAD_WAS_OPEN_ID)))
                    .unwrap_or(false);
                let load_button = ui.add_sized(
                    egui::vec2(PATCH_LOAD_BUTTON_WIDTH, row_height),
                    egui::Button::new("Load"),
                );
                let load_popup_open = egui::Popup::menu(&load_button)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .width(PATCH_LOAD_POPUP_WIDTH)
                    .show(|ui| {
                        patch_mgr.refresh();
                        ui.set_min_width(PATCH_LOAD_POPUP_WIDTH);

                        let filter_id = egui::Id::new(PATCH_LOAD_FILTER_ID);
                        let mut filter = ui.data_mut(|data| {
                            data.get_temp_mut_or_default::<String>(filter_id).clone()
                        });
                        ui.horizontal(|ui| {
                            ui.label("Filter:");
                            let filter_response = ui.add(
                                egui::TextEdit::singleline(&mut filter)
                                    .id(filter_id)
                                    .hint_text("File name...")
                                    .desired_width(ui.available_width()),
                            );
                            if !was_open {
                                filter_response.request_focus();
                            }
                        });
                        ui.data_mut(|data| {
                            *data.get_temp_mut_or_default::<String>(filter_id) = filter
                        });

                        ui.add_space(4.0);
                        let bank_id = egui::Id::new(PATCH_LOAD_BANK_FILTER_ID);
                        let mut selected_bank = ui.data_mut(|data| {
                            data.get_temp_mut_or_default::<Option<usize>>(bank_id)
                                .clone()
                        });
                        ui.horizontal(|ui| {
                            let labels = ["All", "F1", "F2", "F3", "F4", "F5", "F6", "User"];
                            for (i, label) in labels.iter().enumerate() {
                                let bank_value: Option<usize> =
                                    if i == 0 { None } else { Some(i - 1) };
                                let selected = selected_bank == bank_value;
                                if ui
                                    .add_sized(
                                        PATCH_LOAD_BANK_BUTTON_SIZE,
                                        egui::Button::selectable(selected, *label)
                                            .frame_when_inactive(true),
                                    )
                                    .clicked()
                                {
                                    selected_bank = bank_value;
                                }
                            }
                        });
                        ui.data_mut(|data| {
                            *data.get_temp_mut_or_default::<Option<usize>>(bank_id) =
                                selected_bank
                        });

                        ui.separator();

                        if patch_mgr.patch_names.is_empty() {
                            ui.label("No saved patches yet.");
                        } else {
                            let current = patch_mgr.canonical_save_name();
                            let filter = ui.data(|data| {
                                data.get_temp::<String>(filter_id)
                                    .map(|value| value.to_ascii_lowercase())
                                    .unwrap_or_default()
                            });
                            let selected_bank = ui.data(|data| {
                                data.get_temp::<Option<usize>>(egui::Id::new(
                                    PATCH_LOAD_BANK_FILTER_ID,
                                ))
                                .flatten()
                            });
                            let mut selected_name = None;
                            egui::ScrollArea::vertical()
                                .max_height(PATCH_LOAD_POPUP_HEIGHT)
                                .show(ui, |ui| {
                                    if selected_bank.is_none() {
                                        if filter.is_empty() || filter.contains("reset")
                                        {
                                            if ui
                                                .selectable_label(false, PATCH_RESET_LABEL)
                                                .clicked()
                                            {
                                                *patch = Patch::default();
                                                *edit_layer = LayerId::A;
                                                engine.load_program_respecting_mute(
                                                    patch, muted,
                                                );
                                                patch_mgr.set_loaded_patch("", patch);
                                                ui.close();
                                            }
                                        }
                                    }
                                    for name in &patch_mgr.patch_names {
                                        if !filter.is_empty()
                                            && !name.to_ascii_lowercase().contains(&filter)
                                        {
                                            continue;
                                        }
                                        if let Some(bank) = selected_bank {
                                            if bank < 6 {
                                                if patch_factory_bank(name) != Some(bank) {
                                                    continue;
                                                }
                                            } else if patch_factory_bank(name).is_some() {
                                                continue;
                                            }
                                        }
                                        if ui
                                            .selectable_label(current == *name, name.as_str())
                                            .clicked()
                                        {
                                            selected_name = Some(name.clone());
                                        }
                                    }
                                });
                            if let Some(name) = selected_name {
                                ui.close();
                                load_patch_by_name(
                                    patch_mgr,
                                    engine,
                                    patch,
                                    edit_layer,
                                    &name,
                                    muted,
                                );
                            } else if !filter.is_empty() || selected_bank.is_some() {
                                let any_match = patch_mgr.patch_names.iter().any(|name| {
                                    if !filter.is_empty()
                                        && !name.to_ascii_lowercase().contains(&filter)
                                    {
                                        return false;
                                    }
                                    if let Some(bank) = selected_bank {
                                        if bank < 6 {
                                            return patch_factory_bank(name) == Some(bank);
                                        } else {
                                            return patch_factory_bank(name).is_none();
                                        }
                                    }
                                    true
                                });
                                if !any_match {
                                    ui.label("No matching patches.");
                                }
                            }
                        }
                    })
                    .is_some();
                ui.data_mut(|data| {
                    data.insert_temp(egui::Id::new(PATCH_LOAD_WAS_OPEN_ID), load_popup_open);
                });
                if ui
                    .add(egui::Button::new("Save").min_size(egui::vec2(0.0, row_height)))
                    .clicked()
                {
                    let name = patch_mgr.canonical_save_name();
                    if !name.is_empty() {
                        match patch_mgr.save_program(&name, patch) {
                            Ok(()) => patch_mgr.refresh(),
                            Err(err) => eprintln!("Failed to save patch {name}: {err}"),
                        }
                    }
                }
                let send = ui.add_enabled(
                    midi_output_port.is_some(),
                    egui::Button::new("Send").min_size(egui::vec2(0.0, row_height)),
                );
                if send.clicked() {
                    let sent = engine.send_midi_program(patch)
                        || (engine.set_midi_output_port(midi_output_port)
                            && engine.send_midi_program(patch));
                    if !sent {
                        eprintln!("Failed to send Rev2 Program Edit Buffer");
                    }
                }
                send.on_hover_text(if midi_output_port.is_some() {
                    "Send the current program to the MIDI output as a Rev2 Program Edit Buffer"
                } else {
                    "Select a MIDI output device in Settings"
                });
            });
        });
}

fn load_patch_by_name(
    patch_mgr: &mut PatchManager,
    engine: &SynthEngineControl,
    patch: &mut Patch,
    edit_layer: &mut LayerId,
    name: &str,
    muted: bool,
) {
    if let Some(loaded) = patch_mgr.load_patch(name) {
        *patch = loaded;
        *edit_layer = LayerId::A;
        engine.load_program_respecting_mute(patch, muted);
        patch_mgr.set_loaded_patch(name, patch);
    }
}

fn patch_factory_bank(name: &str) -> Option<usize> {
    let bytes = name.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    if bytes[0] != b'F' {
        return None;
    }
    if !(b'1'..=b'6').contains(&bytes[1]) {
        return None;
    }
    if bytes[2] != b'-' {
        return None;
    }
    if !bytes[3].is_ascii_digit() {
        return None;
    }
    if !bytes[4].is_ascii_digit() {
        return None;
    }
    if !bytes[5].is_ascii_digit() {
        return None;
    }
    if bytes[6] != b'-' {
        return None;
    }
    Some((bytes[1] - b'1') as usize)
}

fn play_midi_note(pitch_class: u8, octave: i8) -> u8 {
    let note = i32::from(octave + 1) * 12 + i32::from(pitch_class);
    note.clamp(0, 127) as u8
}
