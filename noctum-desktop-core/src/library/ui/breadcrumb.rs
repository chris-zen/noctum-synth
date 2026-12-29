//! The folders down to the current one, as joined buttons.

use std::sync::Arc;

use eframe::egui;

use crate::library::{
    LibraryPath, Snapshot,
    ui::{command::Dragged, folders::drop_target},
};

/// Stands for the top of the library.
pub(crate) const ROOT_ICON: &str = "🏠";

/// What was done to the breadcrumb.
#[derive(Default)]
pub struct Breadcrumb {
    pub clicked: Option<LibraryPath>,
    pub dropped: Option<(LibraryPath, Arc<Dragged>)>,
}

pub fn breadcrumb(ui: &mut egui::Ui, snapshot: &Snapshot, folder: &LibraryPath) -> Breadcrumb {
    let mut done = Breadcrumb::default();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        for step in ancestors(folder) {
            let name = if step.is_root() {
                ROOT_ICON
            } else {
                step.name()
            };
            let button = egui::Button::selectable(step == *folder, name).frame_when_inactive(true);
            let mut response = ui.add(button);
            if step.is_root() {
                response = response.on_hover_text("Library");
            }
            if !snapshot.is_locked(&step)
                && let Some(dropped) = drop_target(ui, response.rect, &response)
            {
                done.dropped = Some((step.clone(), dropped));
            }
            if response.clicked() {
                done.clicked = Some(step);
            }
        }
    });
    done
}

/// The root, then each folder down to `folder`.
fn ancestors(folder: &LibraryPath) -> Vec<LibraryPath> {
    let mut steps = vec![folder.clone()];
    while let Some(last) = steps.last()
        && !last.is_root()
    {
        steps.push(last.parent());
    }
    steps.reverse();
    steps
}

#[cfg(test)]
mod tests {
    use crate::library::{LibraryPath, ui::breadcrumb::ancestors};

    #[test]
    fn steps_lead_from_the_root_to_the_folder() {
        let folder = LibraryPath::parse("Factory/Rev2/F1").unwrap();
        let steps: Vec<String> = ancestors(&folder).iter().map(ToString::to_string).collect();
        assert_eq!(steps, ["", "Factory", "Factory/Rev2", "Factory/Rev2/F1"]);
        assert_eq!(ancestors(&LibraryPath::root()), [LibraryPath::root()]);
    }
}
