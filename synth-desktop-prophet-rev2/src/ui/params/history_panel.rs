//! The list of earlier states of the program, below the patch bar.

use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;

use synth_prophet::rev2::{LayerId, Patch};

use crate::{
    engine::SynthEngineControl,
    history::{Entry, History, Restored, Source},
    patch_store::PatchManager,
};

const AGE_WIDTH: f32 = 64.0;
const SOURCE_WIDTH: f32 = 120.0;

/// Loads a state from the history into the live synth, with the preset name it had.
fn load_program(
    patch: &mut Patch,
    patch_mgr: &mut PatchManager,
    edit_layer: LayerId,
    engine: &SynthEngineControl,
    muted: bool,
    restored: Restored,
) {
    *patch = restored.patch;
    patch_mgr.restore_loaded_name(&restored.loaded_name, patch);
    engine.reload_program_preserving_edit(patch, edit_layer, muted);
}

/// Undo and redo, from the keyboard or the panel.
pub(crate) fn step(
    history: &mut History,
    forward: bool,
    patch: &mut Patch,
    patch_mgr: &mut PatchManager,
    edit_layer: LayerId,
    engine: &SynthEngineControl,
    muted: bool,
) {
    // What was changed since the last look belongs in the history first.
    history.observe(patch, &patch_mgr.loaded_name, Source::User);
    let program = if forward {
        history.redo()
    } else {
        history.undo()
    };
    if let Some(program) = program {
        load_program(patch, patch_mgr, edit_layer, engine, muted, program);
    }
}

/// Rows the list shows before it scrolls.
const VISIBLE_ROWS: f32 = 4.0;

pub(crate) fn history_panel(
    ui: &mut egui::Ui,
    history: &mut History,
    patch: &mut Patch,
    patch_mgr: &mut PatchManager,
    edit_layer: LayerId,
    engine: &SynthEngineControl,
    muted: bool,
) {
    ui.separator();
    let current = history.current();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let row_height = ui.spacing().interact_size.y;
    let list_height = VISIBLE_ROWS * (row_height + ui.spacing().item_spacing.y);
    let mut go_to = None;
    let mut pin = None;
    let mut name = None;
    let mut remove = None;
    let mut remove_before = None;
    let last_index = history.entries().len().saturating_sub(1);
    egui::ScrollArea::vertical()
        .min_scrolled_height(list_height)
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let entries = history.entries();
            for (index, entry) in entries.iter().enumerate().rev() {
                let here = current == Some(index);
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Sense::click(),
                );
                if here || response.hovered() {
                    let visuals = ui.visuals();
                    let fill = if here {
                        visuals.selection.bg_fill
                    } else {
                        visuals.widgets.hovered.weak_bg_fill
                    };
                    ui.painter().rect_filled(rect, 2.0, fill);
                }
                let text_color = if here {
                    ui.visuals().selection.stroke.color
                } else {
                    ui.visuals().text_color()
                };
                let weak = ui.visuals().weak_text_color();
                let font = egui::TextStyle::Body.resolve(ui.style());
                let paint = |text: String, left: f32, width: f32, color: egui::Color32| {
                    let clip = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + left, rect.top()),
                        egui::vec2(width, row_height),
                    );
                    ui.painter().with_clip_rect(clip).text(
                        egui::pos2(clip.left(), rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        text,
                        font.clone(),
                        color,
                    );
                };
                paint(age(now, entry.at), 6.0, AGE_WIDTH, weak);
                paint(
                    source_text(&entry.source),
                    6.0 + AGE_WIDTH,
                    SOURCE_WIDTH,
                    weak,
                );
                let left = 6.0 + AGE_WIDTH + SOURCE_WIDTH;
                paint(
                    entry_text(entry),
                    left,
                    (rect.width() - left).max(0.0),
                    text_color,
                );
                let hovered = ui.rect_contains_pointer(rect);
                let mut on_button = false;
                if hovered {
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(egui::vec2(2.0, 0.0)))
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        |ui| {
                            if index != last_index {
                                let button = ui
                                    .small_button("Remove")
                                    .on_hover_text("Delete this entry from the list");
                                on_button |= button.contains_pointer();
                                if button.clicked() {
                                    remove = Some(entry.id);
                                }
                            }
                            if index > 0 {
                                let button = ui.small_button("Remove older").on_hover_text(
                                    "Delete the entries before this one (kept ones stay)",
                                );
                                on_button |= button.contains_pointer();
                                if button.clicked() {
                                    remove_before = Some(entry.id);
                                }
                            }
                        },
                    );
                }
                if response.clicked() && !here && !on_button {
                    go_to = Some(entry.id);
                }
                response
                    .on_hover_text("Go back to this state (right-click to keep or name it)")
                    .context_menu(|ui| {
                        let keep = if entry.pinned {
                            "Do not keep"
                        } else {
                            "Keep for good"
                        };
                        if ui.button(keep).clicked() {
                            pin = Some((entry.id, !entry.pinned));
                            ui.close();
                        }
                        ui.label("Name:");
                        let mut text = entry.name.clone().unwrap_or_default();
                        if ui.text_edit_singleline(&mut text).changed() {
                            name = Some((entry.id, text));
                        }
                    });
            }
        });
    if let Some(id) = remove_before {
        history.remove_before(id);
    }
    if let Some(id) = remove {
        history.remove(id);
    }
    if let Some((id, pinned)) = pin {
        history.set_pinned(id, pinned);
    }
    if let Some((id, text)) = name {
        history.set_name(id, &text);
    }
    if let Some(id) = go_to {
        history.observe(patch, &patch_mgr.loaded_name, Source::User);
        if let Some(program) = history.go_to(id) {
            load_program(patch, patch_mgr, edit_layer, engine, muted, program);
        }
    }
}

fn entry_text(entry: &Entry) -> String {
    let text = match &entry.name {
        Some(name) => format!("{name}  ({})", entry.label),
        None => entry.label.clone(),
    };
    if entry.pinned {
        format!("{text}  [kept]")
    } else {
        text
    }
}

fn source_text(source: &Source) -> String {
    match source {
        Source::User => "You".to_owned(),
        Source::Ai(tool) => format!("AI: {tool}"),
    }
}

fn age(now: u64, at: u64) -> String {
    let seconds = now.saturating_sub(at);
    match seconds {
        0..=4 => "now".to_owned(),
        5..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min", seconds / 60),
        3600..=86_399 => format!("{} h", seconds / 3600),
        _ => format!("{} d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::params::history_panel::age;

    #[test]
    fn ages_read_in_the_nearest_unit() {
        assert_eq!(age(100, 100), "now");
        assert_eq!(age(130, 100), "30 s");
        assert_eq!(age(400, 100), "5 min");
        assert_eq!(age(100 + 7200, 100), "2 h");
        assert_eq!(age(100 + 3 * 86_400, 100), "3 d");
    }
}
