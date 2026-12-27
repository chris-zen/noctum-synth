use eframe::egui;

use synth_desktop_core::{
    computer_keyboard::ComputerKeyboard,
    library::LibraryPath,
    widgets::master::{MASTER_KNOB_SIZE, MASTER_KNOB_STROKE},
};
use synth_prophet::rev2::{LayerId, Program};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::{
            history_panel::history_panel,
            keyboard::keyboard_selector,
            monitor::{Monitor, monitor_selector},
            patch_browser::{LivePatch, PatchBrowser},
            state::ParamsState,
        },
        widgets::master_volume,
    },
};

const MODIFIED_SUFFIX: &str = " *";
const PATCH_NAME_WIDTH: f32 = 300.0;
const PATCH_TITLE_WIDTH: f32 = 58.0;
const FRAME_MARGIN_X: i8 = 10;
const FRAME_MARGIN_Y: i8 = 8;
const UNSAVED_NAME: &str = "Unsaved";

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

pub(crate) fn patch_control_bar(
    ui: &mut egui::Ui,
    live: &mut LivePatch<'_>,
    browser: &mut PatchBrowser,
    midi_output_port: Option<&str>,
    history_open: &mut bool,
) {
    let available_width = ui.available_width();
    let was_browsing = browser.is_open();
    browser.apply_shortcut(live);
    // The browser reaches down to the frame's border.
    let mut margin = egui::Margin::symmetric(FRAME_MARGIN_X, FRAME_MARGIN_Y);
    if browser.is_open() {
        margin.bottom = 0;
    }
    egui::Frame::group(ui.style())
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_min_width((available_width - 20.0).max(0.0));
            let row_height = ui.spacing().interact_size.y;
            let button =
                |text: &'static str| egui::Button::new(text).min_size(egui::vec2(0.0, row_height));
            ui.horizontal_wrapped(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(PATCH_TITLE_WIDTH, row_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.strong("Patches");
                    },
                );
                ui.separator();

                let has_patches = !live.patch_mgr.snapshot().patches().is_empty();
                let previous = ui.add_enabled(has_patches, button("◀"));
                if previous.on_hover_text("Previous patch").clicked() {
                    browser.step(live, -1);
                }
                if patch_name(ui, live, row_height).clicked() {
                    browser.toggle(live);
                }
                let next = ui.add_enabled(has_patches, button("▶"));
                if next.on_hover_text("Next patch").clicked() {
                    browser.step(live, 1);
                }
                ui.separator();

                save_buttons(ui, live, browser, row_height);
                if ui
                    .add(button("Init"))
                    .on_hover_text("Start from the init sound")
                    .clicked()
                {
                    live.history.observe(
                        live.patch,
                        &live.patch_mgr.loaded_name,
                        crate::history::Source::User,
                    );
                    *live.patch = Program::default();
                    *live.edit_layer = LayerId::A;
                    live.engine
                        .load_program_respecting_mute(live.patch, live.muted);
                    live.patch_mgr.set_loaded_patch("", live.patch);
                }
                ui.separator();

                send_button(ui, live, midi_output_port, row_height);
                let history_button = ui
                    .add(egui::Button::new("History").selected(*history_open))
                    .on_hover_text("Earlier states of the program, yours and the AI's");
                if history_button.clicked() {
                    *history_open = !*history_open;
                    if *history_open {
                        browser.keep(live.history);
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let open = browser.is_open();
                    let icon = if open { "⏶" } else { "⏷" };
                    if ui
                        .add(button(icon).selected(open))
                        .on_hover_text("Browse patches. Enter keeps the pick, Esc goes back")
                        .clicked()
                    {
                        browser.toggle(live);
                    }
                });
            });
            if let Some(error) = &live.patch_mgr.load_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            // The history and the browser share the room; the last asked for wins.
            if browser.is_open() && !was_browsing {
                *history_open = false;
            }
            browser.show_panel(ui, live, f32::from(FRAME_MARGIN_X));
            if *history_open {
                history_panel(
                    ui,
                    live.history,
                    live.patch,
                    live.patch_mgr,
                    *live.edit_layer,
                    live.engine,
                    live.muted,
                );
            }
        });
}

/// The loaded patch and where it is; clicking it opens the browser.
fn patch_name(ui: &mut egui::Ui, live: &LivePatch<'_>, row_height: f32) -> egui::Response {
    let loaded = live.patch_mgr.loaded_path();
    let mut text = match &loaded {
        Some(path) => bar_name(path),
        None => match live.patch.layer_a.name.trim() {
            "" => UNSAVED_NAME.to_owned(),
            name => name.to_owned(),
        },
    };
    if live.patch_mgr.is_program_modified(live.patch) {
        text.push_str(MODIFIED_SUFFIX);
    }
    let response = ui.add_sized(
        [PATCH_NAME_WIDTH, row_height],
        egui::Button::new(text).truncate(),
    );
    match &loaded {
        Some(path) => response.on_hover_text(path.as_str()),
        None => response.on_hover_text("Not saved in the library"),
    }
}

/// A patch's folder and name, leaving out the folders between a top one and
/// the last.
fn bar_name(path: &LibraryPath) -> String {
    let segments: Vec<&str> = path.segments().collect();
    match segments.as_slice() {
        [] => String::new(),
        [name] => (*name).to_owned(),
        [folder, name] => format!("{folder} › {name}"),
        [top, .., name] => format!("{top} › … › {name}"),
    }
}

fn save_buttons(
    ui: &mut egui::Ui,
    live: &mut LivePatch<'_>,
    browser: &mut PatchBrowser,
    row_height: f32,
) {
    let in_place = live.patch_mgr.save_in_place();
    let size = egui::vec2(0.0, row_height);
    let hover = match &in_place {
        Some(path) => format!("Save over {path}"),
        None => "Save under a new name".to_owned(),
    };
    if ui
        .add(egui::Button::new("Save").min_size(size))
        .on_hover_text(hover)
        .clicked()
    {
        match in_place {
            Some(path) => {
                if let Err(err) = live.patch_mgr.save_program(&path, live.patch) {
                    eprintln!("Failed to save patch {path}: {err}");
                }
            }
            None => browser.open_save_as(live.patch, live.patch_mgr),
        }
    }
    if ui
        .add(egui::Button::new("Save As…").min_size(size))
        .clicked()
    {
        browser.open_save_as(live.patch, live.patch_mgr);
    }
}

fn send_button(
    ui: &mut egui::Ui,
    live: &LivePatch<'_>,
    midi_output_port: Option<&str>,
    row_height: f32,
) {
    let engine: &SynthEngineControl = live.engine;
    let send = ui.add_enabled(
        midi_output_port.is_some(),
        egui::Button::new("Send").min_size(egui::vec2(0.0, row_height)),
    );
    if send.clicked() {
        let sent = engine.send_midi_program(live.patch)
            || (engine.set_midi_output_port(midi_output_port)
                && engine.send_midi_program(live.patch));
        if !sent {
            eprintln!("Failed to send Rev2 Program Edit Buffer");
        }
    }
    send.on_hover_text(if midi_output_port.is_some() {
        "Send the current program to the MIDI output as a Rev2 Program Edit Buffer"
    } else {
        "Select a MIDI output device in Settings"
    });
}

#[cfg(test)]
mod tests {
    use synth_desktop_core::library::LibraryPath;

    use crate::ui::params::patches::bar_name;

    #[test]
    fn the_bar_shows_the_top_folder_and_the_name() {
        let shown = |path| bar_name(&LibraryPath::parse(path).unwrap());
        assert_eq!(shown("Pad"), "Pad");
        assert_eq!(shown("Bass/Deep"), "Bass › Deep");
        assert_eq!(
            shown("Factory/Prophet-Rev2/Bank 1/F1-001-Pad"),
            "Factory › … › F1-001-Pad"
        );
    }
}
