//! The browser panel: breadcrumb, search, the folders and the patches.
//!
//! All patches below the current folder are listed, top to bottom in as many
//! columns as fit, scrolling sideways, so a short panel still shows many. Picking one loads it at
//! once: the app keeps what was loaded before, to go back to.

use std::collections::BTreeSet;

use eframe::egui;

use serde::{Deserialize, Serialize};

use crate::library::{
    ItemKind, LibraryPath, Origin, Snapshot, TrashEntry,
    ui::{
        breadcrumb::breadcrumb,
        command::{Command, Dragged, Item},
        folders::{FolderColumn, FolderEvent, ROW_PADDING, paint_row},
        manage::Change,
        menu::{MenuChoice, patch_menu},
        rename::Renaming,
    },
};
use crate::widgets::segmented::{segment, segmented};

const DEFAULT_HEIGHT: f32 = 220.0;
const MIN_HEIGHT: f32 = 120.0;
const MAX_HEIGHT: f32 = 600.0;
/// The most of the window the panel may take.
const WINDOW_SHARE: f32 = 0.55;
const FOLDER_COLUMN_WIDTH: f32 = 170.0;
const MIN_COLUMN_WIDTH: f32 = 190.0;
const MAX_COLUMN_WIDTH: f32 = 340.0;
/// Width allowed per character of the longest name, to size the columns.
const CHARACTER_WIDTH: f32 = 7.5;
const DIVIDER_GAP: f32 = 6.0;
const SEARCH_WIDTH: f32 = 200.0;
/// How far the panel's bottom edge is grabbed from, above and below.
const RESIZE_REACH: (f32, f32) = (3.0, 5.0);
const SEARCH_ID: &str = "library_browser_search";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserKey {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    /// Close, keeping the loaded patch.
    Keep,
    /// Close, going back to the sound from before browsing.
    Revert,
    Search,
    /// Rename the loaded or the selected patch.
    Rename,
    /// Move the loaded or the selected patches to the trash.
    Trash,
    /// Open or close the browser.
    Toggle,
}

/// Removes the browser's keys from `input` before egui and the app's other
/// shortcuts see them. While `searching`, the search box keeps the keys that
/// move its cursor, and Esc leaves it.
pub fn take_browser_keys(
    input: &mut egui::RawInput,
    open: bool,
    searching: bool,
) -> Vec<BrowserKey> {
    let mut keys = Vec::new();
    input.events.retain(|event| {
        let egui::Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return true;
        };
        let Some(taken) = browser_key(*key, *modifiers, open, searching) else {
            return true;
        };
        let once = matches!(
            taken,
            BrowserKey::Keep
                | BrowserKey::Revert
                | BrowserKey::Toggle
                | BrowserKey::Rename
                | BrowserKey::Trash
        );
        if !(once && *repeat) {
            keys.push(taken);
        }
        false
    });
    keys
}

/// What the panel remembers between runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    pub folder: LibraryPath,
    pub origin: Origin,
    pub height: f32,
    /// Whether each patch loaded by browsing plays a short note.
    pub preview_note: bool,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            folder: LibraryPath::root(),
            origin: Origin::All,
            height: DEFAULT_HEIGHT,
            preview_note: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserAction {
    /// Load `patch` at once; `list` is what it was picked from.
    Load {
        patch: LibraryPath,
        list: Vec<LibraryPath>,
    },
    Keep,
    Revert,
    /// For [`Manager::run`](crate::library::ui::Manager::run).
    Manage(Command),
}

#[derive(Default)]
pub struct Browser {
    pub settings: BrowserSettings,
    query: String,
    /// Whether a search covers the whole library, not the current folder.
    everywhere: bool,
    /// Rows of a column and columns in view, as last drawn.
    rows: usize,
    columns: usize,
    /// Scroll the loaded patch into view at the next draw.
    reveal: bool,
    focus_search: bool,
    /// What the list last showed; a different one starts at its first column.
    shown: Option<Listing>,
    /// Patches picked with Cmd or Shift, to act on together.
    selected: BTreeSet<LibraryPath>,
    /// Where a Shift pick starts from.
    anchor: Option<LibraryPath>,
    renaming: Option<Renaming>,
    /// Showing the trash in place of the patches.
    in_trash: bool,
}

#[derive(PartialEq, Eq)]
struct Listing {
    folder: LibraryPath,
    query: String,
    origin: Origin,
    everywhere: bool,
}

impl Browser {
    pub fn new(settings: BrowserSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Call when the panel is shown. It stays on the folder it was left on.
    pub fn opened(&mut self, snapshot: &Snapshot) {
        if !self.settings.folder.is_root() && !snapshot.folders().contains(&self.settings.folder) {
            self.settings.folder = LibraryPath::root();
        }
        self.query.clear();
        self.selected.clear();
        self.renaming = None;
        self.in_trash = false;
        self.reveal = true;
    }

    pub fn open_folder(&mut self, folder: LibraryPath) {
        self.settings.folder = folder;
        self.selected.clear();
        self.renaming = None;
        self.in_trash = false;
        self.reveal = true;
    }

    /// Shows a field in place of the item's name.
    pub fn start_rename(&mut self, item: Item) {
        self.renaming = Some(Renaming::new(item));
    }

    /// Keeps up with a moved or trashed item.
    pub fn follow(&mut self, change: &Change) {
        let folder = Item::folder(self.settings.folder.clone());
        if !folder.path.is_root() {
            self.settings.folder = change
                .follow(&folder)
                .unwrap_or_else(|| folder.path.parent());
        }
        self.selected = std::mem::take(&mut self.selected)
            .into_iter()
            .filter_map(|path| change.follow(&Item::patch(path)))
            .collect();
        self.renaming = None;
        self.reveal = true;
    }

    pub fn search_has_focus(ctx: &egui::Context) -> bool {
        ctx.memory(|memory| memory.has_focus(egui::Id::new(SEARCH_ID)))
    }

    /// Draws the panel at the bottom of a frame with `margin` at its sides and
    /// none below, so that its lines meet the frame's border.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        loaded: Option<&LibraryPath>,
        keys: &[BrowserKey],
        margin: f32,
    ) -> Vec<BrowserAction> {
        let mut actions = Vec::new();
        let edges = egui::Rangef::new(
            ui.max_rect().left() - margin,
            ui.max_rect().right() + margin,
        );
        ui.add_space(DIVIDER_GAP);
        divider(ui, edges);
        self.header(ui, snapshot, &mut actions);
        let header_line = divider(ui, edges);
        // Searching leaves the trash, which has no search.
        self.in_trash &= self.query.is_empty();
        // In the trash there is nothing to step through or load.
        let listed = if self.in_trash {
            Vec::new()
        } else {
            self.listed(snapshot)
        };
        self.selected.retain(|path| listed.contains(&path));
        let mut current = loaded.and_then(|path| listed.iter().position(|&found| found == path));
        for &key in keys {
            match key {
                BrowserKey::Keep => actions.push(BrowserAction::Keep),
                BrowserKey::Revert => actions.push(BrowserAction::Revert),
                BrowserKey::Search => self.focus_search = true,
                BrowserKey::Toggle => {}
                BrowserKey::Rename => {
                    let targets = self.targets(&listed, current);
                    if let [patch] = targets.as_slice()
                        && !snapshot.is_locked(patch)
                    {
                        self.start_rename(Item::patch(patch.clone()));
                    }
                }
                BrowserKey::Trash => {
                    let targets = self.targets(&listed, current);
                    if !targets.is_empty() && !targets.iter().any(|path| snapshot.is_locked(path)) {
                        let items = targets.into_iter().map(Item::patch).collect();
                        actions.push(BrowserAction::Manage(Command::Trash(items)));
                    }
                }
                movement => {
                    let delta = self.delta(movement);
                    self.selected.clear();
                    if let Some(index) = step(current, listed.len(), delta) {
                        current = Some(index);
                        self.reveal = true;
                        actions.push(load(&listed, index));
                    }
                }
            }
        }
        // As tall as whole rows and the scroll bar, leaving nothing over.
        let row_height = ui.spacing().interact_size.y;
        let scroll_bar = ui.spacing().scroll.bar_width;
        let wanted = self
            .settings
            .height
            .min(ui.ctx().content_rect().height() * WINDOW_SHARE)
            .max(MIN_HEIGHT);
        self.rows = (((wanted - scroll_bar) / row_height).floor() as usize).max(1);
        let height = self.rows as f32 * row_height + scroll_bar;
        let content = ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.set_height(height);
                let chosen = FolderColumn {
                    snapshot,
                    current: &self.settings.folder,
                    in_trash: self.in_trash,
                    renaming: &mut self.renaming,
                }
                .show(ui, FOLDER_COLUMN_WIDTH, height);
                let line = ui.cursor().left();
                ui.add_space(DIVIDER_GAP);
                if self.in_trash {
                    actions.extend(trash_list(ui, snapshot.trash(), height));
                } else {
                    self.patch_list(ui, snapshot, &listed, current, height, &mut actions);
                }
                (line, chosen)
            },
        );
        let (line, chosen) = content.inner;
        let bottom = content.response.rect.bottom();
        ui.painter().vline(
            line,
            egui::Rangef::new(header_line, bottom),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        self.resize_edge(ui, edges, bottom);
        // Only now: what was drawn belongs to the folder shown until here.
        match chosen {
            Some(FolderEvent::Open(folder)) => self.open_folder(folder),
            Some(FolderEvent::OpenTrash) => {
                self.query.clear();
                self.renaming = None;
                self.in_trash = true;
            }
            Some(FolderEvent::Rename(item)) => self.start_rename(item),
            Some(FolderEvent::Ask(command)) => actions.push(BrowserAction::Manage(command)),
            None => {}
        }
        if !actions.is_empty() {
            ui.ctx().request_repaint();
        }
        drag_label(ui.ctx());
        actions
    }

    /// The breadcrumb on the left; search and filters hold to the right, where
    /// they stay put however long the breadcrumb gets.
    fn header(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, actions: &mut Vec<BrowserAction>) {
        let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(
            size,
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.toggle_value(&mut self.settings.preview_note, "♪")
                    .on_hover_text("Play a short note on each patch you pick");
                segmented(ui, |ui| {
                    // Laid out from the right.
                    let origins = [
                        (Origin::User, "User"),
                        (Origin::Factory, "Factory"),
                        (Origin::All, "All"),
                    ];
                    for (index, (origin, label)) in origins.into_iter().enumerate() {
                        let selected = self.settings.origin == origin;
                        let button = egui::Button::selectable(selected, label);
                        let button = segment(ui, button, origins.len() - 1 - index, origins.len());
                        if ui.add(button).clicked() {
                            self.settings.origin = origin;
                            self.reveal = true;
                        }
                    }
                });
                // Keeps its room while hidden, so the search box does not move.
                let clear = ui.add_visible(!self.query.is_empty(), egui::Button::new("✖"));
                if clear.on_hover_text("Clear").clicked() {
                    self.query.clear();
                }
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(egui::Id::new(SEARCH_ID))
                        .hint_text("Search")
                        .desired_width(SEARCH_WIDTH),
                );
                if std::mem::take(&mut self.focus_search) {
                    search.request_focus();
                }
                if self.filtering() && !self.settings.folder.is_root() {
                    let folder = self.settings.folder.name().to_owned();
                    ui.radio_value(&mut self.everywhere, true, "Everywhere");
                    ui.radio_value(&mut self.everywhere, false, folder);
                    ui.label("In:");
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.shrink_clip_rect(ui.max_rect());
                    let crumbs = breadcrumb(ui, snapshot, &self.settings.folder);
                    if let Some(folder) = crumbs.clicked {
                        self.open_folder(folder);
                    }
                    if let Some((to, dropped)) = crumbs.dropped {
                        let items = dropped.0.clone();
                        actions.push(BrowserAction::Manage(Command::Move { items, to }));
                    }
                    if self.in_trash {
                        ui.label("› Trash");
                    }
                });
            },
        );
    }

    fn filtering(&self) -> bool {
        !self.query.trim().is_empty() || self.settings.origin != Origin::All
    }

    fn scope(&self) -> LibraryPath {
        if self.filtering() && self.everywhere {
            LibraryPath::root()
        } else {
            self.settings.folder.clone()
        }
    }

    fn listed<'a>(&self, snapshot: &'a Snapshot) -> Vec<&'a LibraryPath> {
        snapshot.search(&self.query, &self.scope(), self.settings.origin)
    }

    fn delta(&self, key: BrowserKey) -> isize {
        let rows = self.rows.max(1) as isize;
        let page = rows * self.columns.max(1) as isize;
        match key {
            BrowserKey::Up => -1,
            BrowserKey::Down => 1,
            BrowserKey::Left => -rows,
            BrowserKey::Right => rows,
            BrowserKey::PageUp => -page,
            BrowserKey::PageDown => page,
            BrowserKey::Keep
            | BrowserKey::Revert
            | BrowserKey::Search
            | BrowserKey::Rename
            | BrowserKey::Trash
            | BrowserKey::Toggle => 0,
        }
    }

    /// What a key acts on: the selection, or the loaded patch if it is listed.
    fn targets(&self, listed: &[&LibraryPath], current: Option<usize>) -> Vec<LibraryPath> {
        if self.in_trash {
            Vec::new()
        } else if self.selected.is_empty() {
            current
                .map(|index| listed[index].clone())
                .into_iter()
                .collect()
        } else {
            self.selected.iter().cloned().collect()
        }
    }

    /// A click on the patch at `index`: with Cmd or Shift it adds to the
    /// selection, without it loads.
    fn click(
        &mut self,
        listed: &[&LibraryPath],
        index: usize,
        current: Option<usize>,
        modifiers: egui::Modifiers,
        actions: &mut Vec<BrowserAction>,
    ) {
        let patch = listed[index];
        if !modifiers.command && !modifiers.shift {
            self.selected.clear();
            self.anchor = Some(patch.clone());
            actions.push(load(listed, index));
            return;
        }
        // The loaded patch looks picked already, so it is part of a new selection.
        if self.selected.is_empty()
            && let Some(current) = current
        {
            self.selected.insert(listed[current].clone());
            self.anchor = Some(listed[current].clone());
        }
        let anchor = self
            .anchor
            .as_ref()
            .and_then(|anchor| listed.iter().position(|&found| found == anchor));
        if modifiers.shift
            && let Some(anchor) = anchor
        {
            let range = anchor.min(index)..=anchor.max(index);
            self.selected
                .extend(listed[range].iter().map(|&path| path.clone()));
        } else {
            if !self.selected.remove(patch) {
                self.selected.insert(patch.clone());
            }
            self.anchor = Some(patch.clone());
        }
    }

    fn patch_list(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        listed: &[&LibraryPath],
        current: Option<usize>,
        height: f32,
        actions: &mut Vec<BrowserAction>,
    ) {
        if listed.is_empty() {
            ui.weak("No patches.");
            return;
        }
        let longest = listed
            .iter()
            .map(|path| path.name().chars().count())
            .max()
            .unwrap_or(0);
        let column_width =
            (longest as f32 * CHARACTER_WIDTH).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        let listing = Some(Listing {
            folder: self.settings.folder.clone(),
            query: self.query.clone(),
            origin: self.settings.origin,
            everywhere: self.everywhere,
        });
        let changed = self.shown != listing;
        self.shown = listing;
        self.reveal |= changed;
        // A field or a pick that is no longer on show cannot be seen to.
        if changed {
            self.selected.clear();
            self.renaming
                .take_if(|renaming| renaming.item.kind == ItemKind::Patch);
        }
        let reveal = std::mem::take(&mut self.reveal);
        ui.scope(|ui| {
            // The wheel scrolls sideways, the only way the list goes.
            ui.style_mut().always_scroll_the_only_direction = true;
            let row_height = ui.spacing().interact_size.y;
            let rows = self.rows;
            let columns = listed.len().div_ceil(rows);
            let mut scroll_area = egui::ScrollArea::horizontal()
                .id_salt("library_patches")
                .max_height(height)
                .auto_shrink(false);
            if changed {
                scroll_area = scroll_area.horizontal_scroll_offset(0.0);
            }
            scroll_area.show_viewport(ui, |ui, viewport| {
                self.columns = ((viewport.width() / column_width) as usize).max(1);
                ui.set_min_size(egui::vec2(
                    columns as f32 * column_width,
                    rows as f32 * row_height,
                ));
                let origin = ui.min_rect().min;
                let cell = |index: usize| {
                    let corner = egui::vec2(
                        (index / rows) as f32 * column_width,
                        (index % rows) as f32 * row_height,
                    );
                    egui::Rect::from_min_size(
                        origin + corner,
                        egui::vec2(column_width - ROW_PADDING, row_height),
                    )
                };
                let first = (viewport.min.x / column_width) as usize * rows;
                let last = (viewport.max.x / column_width) as usize * rows + rows;
                for (index, path) in listed.iter().enumerate().take(last).skip(first) {
                    let rect = cell(index);
                    // Cells out of view would still be there for accessibility.
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    self.patch_cell(ui, snapshot, rect, listed, index, path, current, actions);
                }
                if reveal && let Some(index) = current {
                    // Whole columns, so none is left cut at the start.
                    let first =
                        first_column(index / rows, viewport.min.x / column_width, self.columns);
                    // egui stops an item spacing short of the target.
                    let spacing = ui.spacing().item_spacing.x;
                    let mut view = cell(first * rows).translate(egui::vec2(spacing, 0.0));
                    view.set_width(viewport.width());
                    ui.scroll_to_rect(view, Some(egui::Align::Min));
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn patch_cell(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        rect: egui::Rect,
        listed: &[&LibraryPath],
        index: usize,
        path: &LibraryPath,
        current: Option<usize>,
        actions: &mut Vec<BrowserAction>,
    ) {
        if let Some(renaming) = self
            .renaming
            .as_mut()
            .filter(|found| found.item.kind == ItemKind::Patch && found.item.path == *path)
        {
            if let Some(command) = renaming.show(ui, rect) {
                self.renaming = None;
                actions.extend(command.map(BrowserAction::Manage));
            }
            return;
        }
        let response = ui.interact(
            rect,
            ui.id().with(("patch", index)),
            egui::Sense::click_and_drag(),
        );
        let picked = self.selected.contains(path);
        let selected = picked || current == Some(index);
        paint_row(ui, rect, &response, selected, path.name(), None);
        // What is dragged or right-clicked: the selection it is part of.
        let group = || {
            if picked {
                self.selected.iter().cloned().collect()
            } else {
                vec![path.clone()]
            }
        };
        if response.drag_started() {
            let patches: Vec<LibraryPath> = group();
            if !patches.iter().any(|patch| snapshot.is_locked(patch)) {
                let items = patches.into_iter().map(Item::patch).collect();
                response.dnd_set_drag_payload(Dragged(items));
            }
        }
        let mut choice = None;
        response.context_menu(|ui| choice = patch_menu(ui, snapshot, &group()));
        match choice {
            Some(MenuChoice::Load) => actions.push(load(listed, index)),
            Some(MenuChoice::Rename(item)) => self.start_rename(item),
            Some(MenuChoice::Ask(command)) => actions.push(BrowserAction::Manage(command)),
            None => {}
        }
        if response.clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            self.click(listed, index, current, modifiers, actions);
            if response.double_clicked() && self.selected.is_empty() {
                actions.push(BrowserAction::Keep);
            }
        }
        response.on_hover_text(path.as_str());
    }

    /// The frame's bottom border drags the panel taller or shorter.
    fn resize_edge(&mut self, ui: &egui::Ui, edges: egui::Rangef, bottom: f32) {
        let (above, below) = RESIZE_REACH;
        let rect = egui::Rect::from_x_y_ranges(edges, bottom - above..=bottom + below);
        let response = ui.interact(rect, ui.id().with("resize"), egui::Sense::drag());
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            ui.painter()
                .hline(edges, bottom, ui.style().interact(&response).fg_stroke);
        }
        if response.dragged() {
            self.settings.height =
                (self.settings.height + response.drag_delta().y).clamp(MIN_HEIGHT, MAX_HEIGHT);
        }
    }
}

/// A line from one side of the frame to the other; returns its height.
fn divider(ui: &mut egui::Ui, edges: egui::Rangef) -> f32 {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), stroke.width));
    ui.painter().hline(edges, rect.center().y, stroke);
    rect.center().y
}

fn browser_key(
    key: egui::Key,
    modifiers: egui::Modifiers,
    open: bool,
    searching: bool,
) -> Option<BrowserKey> {
    if modifiers.command && !modifiers.shift && !modifiers.alt {
        return match key {
            egui::Key::O => Some(BrowserKey::Toggle),
            egui::Key::F if open => Some(BrowserKey::Search),
            _ => None,
        };
    }
    if !open || !modifiers.is_none() {
        return None;
    }
    match key {
        egui::Key::F2 if !searching => Some(BrowserKey::Rename),
        egui::Key::Backspace | egui::Key::Delete if !searching => Some(BrowserKey::Trash),
        egui::Key::ArrowUp => Some(BrowserKey::Up),
        egui::Key::ArrowDown => Some(BrowserKey::Down),
        egui::Key::PageUp => Some(BrowserKey::PageUp),
        egui::Key::PageDown => Some(BrowserKey::PageDown),
        egui::Key::Enter => Some(BrowserKey::Keep),
        egui::Key::ArrowLeft if !searching => Some(BrowserKey::Left),
        egui::Key::ArrowRight if !searching => Some(BrowserKey::Right),
        egui::Key::Escape if !searching => Some(BrowserKey::Revert),
        _ => None,
    }
}

/// Where `delta` steps from `current` lead in a list of `len`, stopping at its
/// ends. With nothing current, the first step goes to an end. `None` if that
/// moves nowhere.
fn step(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let next = match current {
        Some(index) => index.saturating_add_signed(delta).min(last),
        None if delta < 0 => last,
        None => 0,
    };
    (Some(next) != current).then_some(next)
}

/// The column to start the view at so that `column` shows, given where it
/// starts now, in columns, and how many fit.
fn first_column(column: usize, start: f32, fit: usize) -> usize {
    // A hair past a column's start still counts as that column.
    let whole = (start - 0.05).ceil() as usize;
    if column < whole {
        column
    } else if column >= whole + fit {
        column + 1 - fit
    } else {
        whole
    }
}

fn load(listed: &[&LibraryPath], index: usize) -> BrowserAction {
    BrowserAction::Load {
        patch: listed[index].clone(),
        list: listed.iter().map(|&path| path.clone()).collect(),
    }
}

/// What the trash holds, each with a button to put it back.
fn trash_list(ui: &mut egui::Ui, entries: &[TrashEntry], height: f32) -> Option<BrowserAction> {
    let mut action = None;
    if entries.is_empty() {
        ui.weak("The trash is empty.");
        return action;
    }
    ui.vertical(|ui| {
        egui::ScrollArea::vertical()
            .id_salt("library_trash")
            .max_height(height)
            .auto_shrink(false)
            .show(ui, |ui| {
                for entry in entries {
                    ui.horizontal(|ui| {
                        if ui.button("Restore").clicked() {
                            let restore = Command::Restore(entry.id.clone());
                            action = Some(BrowserAction::Manage(restore));
                        }
                        let kind = match entry.kind {
                            ItemKind::Folder => " (folder)",
                            ItemKind::Patch => "",
                        };
                        ui.label(format!("{}{kind}", entry.path.name()));
                        let from = entry.path.parent();
                        if !from.is_root() {
                            ui.weak(format!("from {from}"));
                        }
                    });
                }
            });
    });
    action
}

/// Names what is being dragged, beside the pointer.
fn drag_label(ctx: &egui::Context) {
    let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ctx) else {
        return;
    };
    let Some(pointer) = ctx.pointer_interact_pos() else {
        return;
    };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    egui::Area::new(egui::Id::new("library_drag"))
        .fixed_pos(pointer + egui::vec2(12.0, 8.0))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(dragged.label());
            });
        });
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use crate::library::{
        LibraryPath, Origin, Snapshot,
        ui::browser::{Browser, BrowserKey, first_column, step, take_browser_keys},
    };

    #[test]
    fn keys_are_taken_only_while_they_mean_something_to_the_browser() {
        let taken = |key, modifiers, open, searching| {
            let mut input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let keys = take_browser_keys(&mut input, open, searching);
            assert_eq!(keys.is_empty(), !input.events.is_empty());
            keys.first().copied()
        };
        let none = egui::Modifiers::NONE;
        let command = egui::Modifiers::COMMAND;
        assert_eq!(
            taken(egui::Key::ArrowLeft, none, true, false),
            Some(BrowserKey::Left)
        );
        assert_eq!(taken(egui::Key::ArrowLeft, none, true, true), None);
        assert_eq!(taken(egui::Key::Escape, none, true, true), None);
        assert_eq!(
            taken(egui::Key::ArrowDown, none, true, true),
            Some(BrowserKey::Down)
        );
        assert_eq!(taken(egui::Key::ArrowDown, none, false, false), None);
        assert_eq!(
            taken(egui::Key::O, command, false, false),
            Some(BrowserKey::Toggle)
        );
        assert_eq!(taken(egui::Key::F, command, false, false), None);
        assert_eq!(taken(egui::Key::F, none, true, false), None);
    }

    #[test]
    fn steps_stop_at_the_ends_of_the_list() {
        assert_eq!(step(Some(0), 10, 1), Some(1));
        assert_eq!(step(Some(8), 10, 4), Some(9));
        assert_eq!(step(Some(2), 10, -4), Some(0));
        assert_eq!(step(Some(0), 10, -1), None);
        assert_eq!(step(None, 10, 1), Some(0));
        assert_eq!(step(None, 10, -1), Some(9));
        assert_eq!(step(None, 0, 1), None);
    }

    #[test]
    fn the_view_moves_by_whole_columns() {
        assert_eq!(first_column(1, 0.0, 3), 0);
        assert_eq!(first_column(3, 0.0, 3), 1);
        assert_eq!(first_column(1, 4.0, 3), 1);
        assert_eq!(first_column(5, 2.5, 3), 3);
    }

    #[test]
    fn a_folder_lists_all_patches_below_it() {
        let snapshot = sample();
        let mut browser = Browser::default();
        browser.settings.folder = path("Bass");
        let listed = |browser: &Browser| {
            browser
                .listed(&snapshot)
                .into_iter()
                .map(LibraryPath::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(&browser), ["Bass/Deep", "Bass/Sub/Deeper"]);
        browser.query = "deep".into();
        assert_eq!(listed(&browser), ["Bass/Deep", "Bass/Sub/Deeper"]);
        browser.everywhere = true;
        assert_eq!(
            listed(&browser),
            ["Bass/Deep", "Bass/Sub/Deeper", "Seq/Deep"]
        );
        browser.query.clear();
        browser.settings.origin = Origin::Factory;
        assert!(listed(&browser).is_empty());
    }

    #[test]
    fn cmd_and_shift_pick_several_without_loading() {
        let patches = ["a", "b", "c", "d"].map(path);
        let listed: Vec<&LibraryPath> = patches.iter().collect();
        let mut browser = Browser::default();
        let mut actions = Vec::new();
        let mut click = |browser: &mut Browser, index, modifiers| {
            browser.click(&listed, index, Some(0), modifiers, &mut actions);
            browser
                .selected
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(click(&mut browser, 2, egui::Modifiers::COMMAND), ["a", "c"]);
        assert_eq!(click(&mut browser, 0, egui::Modifiers::COMMAND), ["c"]);
        assert_eq!(
            click(&mut browser, 3, egui::Modifiers::SHIFT),
            ["a", "b", "c", "d"]
        );
        assert!(click(&mut browser, 1, egui::Modifiers::NONE).is_empty());
        assert_eq!(actions.len(), 1);
    }

    #[test]
    fn opening_leaves_a_folder_that_is_gone() {
        let mut browser = Browser::default();
        browser.settings.folder = path("Gone");
        browser.opened(&sample());
        assert!(browser.settings.folder.is_root());
    }

    fn sample() -> Snapshot {
        Snapshot::new(
            ["Bass", "Bass/Sub", "Seq"].map(path).to_vec(),
            ["Bass/Deep", "Bass/Sub/Deeper", "Seq/Deep"]
                .map(path)
                .to_vec(),
        )
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
