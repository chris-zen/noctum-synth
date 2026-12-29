//! The right-click menus.

use eframe::egui;

use crate::library::{
    LibraryPath, Snapshot,
    ui::command::{Command, Item},
};

const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else {
    "Show in file manager"
};

pub(crate) enum MenuChoice {
    Load,
    Rename(Item),
    Ask(Command),
}

/// The menu of `patches`: the one clicked, or the selection it is part of.
pub(crate) fn patch_menu(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    patches: &[LibraryPath],
) -> Option<MenuChoice> {
    let mut choice = None;
    let single = match patches {
        [patch] => Some(patch),
        _ => None,
    };
    let locked = patches.iter().any(|patch| snapshot.is_locked(patch));
    if single.is_some() && entry(ui, "Load", "") {
        choice = Some(MenuChoice::Load);
    }
    if locked {
        if entry(ui, "Duplicate to...", "") {
            choice = Some(MenuChoice::Ask(Command::ChooseCopy(patches.to_vec())));
        }
    } else {
        if let Some(patch) = single
            && entry(ui, "Rename", "F2")
        {
            choice = Some(MenuChoice::Rename(Item::patch(patch.clone())));
        }
        if entry(ui, "Duplicate", "") {
            choice = Some(MenuChoice::Ask(Command::Duplicate(patches.to_vec())));
        }
        if entry(ui, "Move to...", "") {
            let items = patches.iter().cloned().map(Item::patch).collect();
            choice = Some(MenuChoice::Ask(Command::ChooseDestination(items)));
        }
    }
    if let Some(patch) = single
        && entry(ui, REVEAL_LABEL, "")
    {
        choice = Some(MenuChoice::Ask(Command::Reveal(Item::patch(patch.clone()))));
    }
    ui.separator();
    if locked {
        ui.weak("🔒 Factory: read-only");
    } else if entry(ui, "Move to trash", "Del") {
        let items = patches.iter().cloned().map(Item::patch).collect();
        choice = Some(MenuChoice::Ask(Command::Trash(items)));
    }
    choice
}

pub(crate) fn folder_menu(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    folder: &LibraryPath,
) -> Option<MenuChoice> {
    let mut choice = None;
    let item = Item::folder(folder.clone());
    if !snapshot.is_locked(folder) {
        if entry(ui, "Rename", "") {
            choice = Some(MenuChoice::Rename(item.clone()));
        }
        if entry(ui, "New folder inside", "") {
            choice = Some(MenuChoice::Ask(Command::NewFolder(folder.clone())));
        }
        if entry(ui, "Move to...", "") {
            let items = vec![item.clone()];
            choice = Some(MenuChoice::Ask(Command::ChooseDestination(items)));
        }
    }
    if entry(ui, REVEAL_LABEL, "") {
        choice = Some(MenuChoice::Ask(Command::Reveal(item.clone())));
    }
    ui.separator();
    if snapshot.is_locked(folder) {
        ui.weak("🔒 Factory: read-only");
    } else if entry(ui, "Move to trash", "") {
        choice = Some(MenuChoice::Ask(Command::Trash(vec![item])));
    }
    choice
}

fn entry(ui: &mut egui::Ui, label: &str, shortcut: &str) -> bool {
    let clicked = ui
        .add(egui::Button::new(label).shortcut_text(shortcut))
        .clicked();
    if clicked {
        ui.close();
    }
    clicked
}
