//! The list of earlier states of the program, below the patch bar.

use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;

use synth_prophet::rev2::{LayerId, Patch};

use crate::{
    engine::SynthEngineControl,
    history::{Entry, History, Source},
};

const LIST_HEIGHT: f32 = 190.0;
const AGE_WIDTH: f32 = 64.0;
const SOURCE_WIDTH: f32 = 120.0;

/// Loads `patch` into the live synth, as when a patch is loaded.
pub(crate) fn load_program(
    patch: &mut Patch,
    edit_layer: LayerId,
    engine: &SynthEngineControl,
    muted: bool,
    program: Patch,
) {
    *patch = program;
    engine.reload_program_preserving_edit(patch, edit_layer, muted);
}

/// Undo and redo, from the keyboard or the panel.
pub(crate) fn step(
    history: &mut History,
    forward: bool,
    patch: &mut Patch,
    edit_layer: LayerId,
    engine: &SynthEngineControl,
    muted: bool,
) {
    // What was changed since the last look belongs in the history first.
    history.observe(patch, Source::User);
    let program = if forward {
        history.redo()
    } else {
        history.undo()
    };
    if let Some(program) = program {
        load_program(patch, edit_layer, engine, muted, program);
    }
}

pub(crate) fn history_panel(
    ui: &mut egui::Ui,
    history: &mut History,
    patch: &mut Patch,
    edit_layer: LayerId,
    engine: &SynthEngineControl,
    muted: bool,
) {
    ui.separator();
    let current = history.current();
    let count = history.entries().len();
    ui.horizontal(|ui| {
        ui.strong("History");
        let can_undo = current.is_some_and(|index| index > 0);
        let can_redo = current.is_some_and(|index| index + 1 < count);
        if ui
            .add_enabled(can_undo, egui::Button::new("Undo"))
            .on_hover_text("One change back (Cmd/Ctrl+Z)")
            .clicked()
        {
            step(history, false, patch, edit_layer, engine, muted);
        }
        if ui
            .add_enabled(can_redo, egui::Button::new("Redo"))
            .on_hover_text("One change forward (Cmd/Ctrl+Shift+Z)")
            .clicked()
        {
            step(history, true, patch, edit_layer, engine, muted);
        }
        ui.weak(format!(
            "{count} changes. Going back deletes nothing; star one to keep it for good."
        ));
    });

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mut go_to = None;
    let mut pin = None;
    let mut name = None;
    egui::ScrollArea::vertical()
        .max_height(LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let entries = history.entries();
            for (index, entry) in entries.iter().enumerate().rev() {
                let here = current == Some(index);
                ui.horizontal(|ui| {
                    let star = if entry.pinned { "★" } else { "☆" };
                    if ui
                        .small_button(star)
                        .on_hover_text("Keep this entry for good")
                        .clicked()
                    {
                        pin = Some((entry.id, !entry.pinned));
                    }
                    ui.add_sized(
                        [AGE_WIDTH, 0.0],
                        egui::Label::new(egui::RichText::new(age(now, entry.at)).weak()),
                    );
                    ui.add_sized(
                        [SOURCE_WIDTH, 0.0],
                        egui::Label::new(source_text(&entry.source)).truncate(),
                    );
                    let response = ui.selectable_label(here, entry_text(entry));
                    if response.clicked() && !here {
                        go_to = Some(entry.id);
                    }
                    response.context_menu(|ui| {
                        ui.label("Name this entry");
                        let mut text = entry.name.clone().unwrap_or_default();
                        if ui.text_edit_singleline(&mut text).changed() {
                            name = Some((entry.id, text));
                        }
                    });
                });
            }
        });
    if let Some((id, pinned)) = pin {
        history.set_pinned(id, pinned);
    }
    if let Some((id, text)) = name {
        history.set_name(id, &text);
    }
    if let Some(id) = go_to {
        history.observe(patch, Source::User);
        if let Some(program) = history.go_to(id) {
            load_program(patch, edit_layer, engine, muted, program);
        }
    }
}

fn entry_text(entry: &Entry) -> String {
    match &entry.name {
        Some(name) => format!("{name}  ({})", entry.label),
        None => entry.label.clone(),
    }
}

fn source_text(source: &Source) -> String {
    match source {
        Source::User => "You".to_owned(),
        Source::Ai(tool) => format!("AI · {tool}"),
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
