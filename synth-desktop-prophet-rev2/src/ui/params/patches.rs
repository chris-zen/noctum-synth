use eframe::egui;

use synth_prophet::rev2::{LayerId, Program};

use synth_desktop_core::computer_keyboard::ComputerKeyboard;

use crate::{
    engine::SynthEngineControl,
    history::History,
    patch_store::PatchManager,
    ui::{
        params::{
            history_panel::history_panel,
            keyboard::keyboard_selector,
            monitor::{Monitor, monitor_selector},
            state::ParamsState,
        },
        widgets::{MASTER_KNOB_SIZE, MASTER_KNOB_STROKE, master_volume},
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

pub(crate) fn command_row(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    analysis_open: &mut bool,
    state: &mut ParamsState,
    monitor: &mut Monitor,
    keyboard: &mut ComputerKeyboard,
) {
    let row_height = ui
        .spacing()
        .interact_size
        .y
        .max(MASTER_KNOB_SIZE + MASTER_KNOB_STROKE * 2.0);
    const MASTER_CLUSTER_WIDTH: f32 = 265.0;

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row_height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if ui.button("Analysis").clicked() {
                *analysis_open = !*analysis_open;
            }

            ui.separator();

            if ui.button("Stop All").clicked() {
                engine.all_notes_off();
            }

            ui.separator();

            keyboard_selector(ui, keyboard);

            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space((ui.available_width() - MASTER_CLUSTER_WIDTH).max(0.0));
            ui.allocate_ui_with_layout(
                egui::vec2(MASTER_CLUSTER_WIDTH, row_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    let mut displayed_volume = state.master_volume;
                    let volume_before_edit = displayed_volume;
                    let muted = monitor.synth_muted();
                    master_volume(ui, &mut displayed_volume, engine, !muted);
                    if muted {
                        if (displayed_volume - volume_before_edit).abs() > f32::EPSILON {
                            state.master_volume = displayed_volume;
                            engine.set_master_volume_audio_only(0.0);
                        }
                    } else {
                        state.master_volume = displayed_volume;
                    }

                    monitor_selector(ui, engine, monitor, state.master_volume);
                },
            );
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn patch_control_bar(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    patch: &mut Program,
    edit_layer: &mut LayerId,
    patch_mgr: &mut PatchManager,
    midi_output_port: Option<&str>,
    muted: bool,
    history: &mut History,
    history_open: &mut bool,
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
                        load_patch_by_name(patch_mgr, engine, patch, edit_layer, &name, muted);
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
                        load_patch_by_name(patch_mgr, engine, patch, edit_layer, &name, muted);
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
                            *data.get_temp_mut_or_default::<Option<usize>>(bank_id)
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
                            *data.get_temp_mut_or_default::<Option<usize>>(bank_id) = selected_bank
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
                            // The popup's room is last frame's size, so without a floor the
                            // list can only shrink; a click in the filter was enough to do it.
                            egui::ScrollArea::vertical()
                                .min_scrolled_height(PATCH_LOAD_POPUP_HEIGHT)
                                .max_height(PATCH_LOAD_POPUP_HEIGHT)
                                .show(ui, |ui| {
                                    if selected_bank.is_none()
                                        && (filter.is_empty() || filter.contains("reset"))
                                        && ui.selectable_label(false, PATCH_RESET_LABEL).clicked()
                                    {
                                        *patch = Program::default();
                                        *edit_layer = LayerId::A;
                                        engine.load_program_respecting_mute(patch, muted);
                                        patch_mgr.set_loaded_patch("", patch);
                                        ui.close();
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
                                    patch_mgr, engine, patch, edit_layer, &name, muted,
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
                let loaded_name = patch_mgr.loaded_name.clone();
                if patch_mgr.is_ai_created(&loaded_name) {
                    let delete = ui
                        .add(egui::Button::new("Delete").min_size(egui::vec2(0.0, row_height)))
                        .on_hover_text("Move this patch, made by the AI, to the trash folder");
                    egui::Popup::menu(&delete)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.label(format!("Move \"{loaded_name}\" to the trash?"));
                            ui.horizontal(|ui| {
                                if ui.button("Move to trash").clicked() {
                                    match patch_mgr.trash_patch(&loaded_name) {
                                        Ok(_) => patch_mgr.set_loaded_patch("", patch),
                                        Err(err) => {
                                            eprintln!("Failed to delete {loaded_name}: {err}")
                                        }
                                    }
                                    ui.close();
                                }
                                if ui.button("Cancel").clicked() {
                                    ui.close();
                                }
                            });
                        });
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
                let history_button = ui
                    .add(egui::Button::new("History").selected(*history_open))
                    .on_hover_text("Earlier states of the program, yours and the AI's");
                if history_button.clicked() {
                    *history_open = !*history_open;
                }
                send.on_hover_text(if midi_output_port.is_some() {
                    "Send the current program to the MIDI output as a Rev2 Program Edit Buffer"
                } else {
                    "Select a MIDI output device in Settings"
                });
            });
            if let Some(error) = &patch_mgr.load_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if *history_open {
                history_panel(ui, history, patch, patch_mgr, *edit_layer, engine, muted);
            }
        });
}

fn load_patch_by_name(
    patch_mgr: &mut PatchManager,
    engine: &SynthEngineControl,
    patch: &mut Program,
    edit_layer: &mut LayerId,
    name: &str,
    muted: bool,
) {
    match patch_mgr.load_patch(name) {
        Ok(loaded) => {
            *patch = loaded;
            *edit_layer = LayerId::A;
            engine.load_program_respecting_mute(patch, muted);
            patch_mgr.set_loaded_patch(name, patch);
        }
        Err(error) => patch_mgr.load_error = Some(error),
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
