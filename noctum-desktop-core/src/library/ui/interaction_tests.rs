//! The browser driven by pointer and keyboard events, without a window.

use eframe::egui;

use crate::library::{
    LibraryPath, Snapshot,
    ui::{
        browser::{Browser, BrowserAction, BrowserKey},
        command::{Command, Item},
    },
};

#[test]
fn f2_renames_the_loaded_patch_where_it_is_listed() {
    let mut screen = Screen::new();
    screen.loaded = Some(path("Pad"));
    screen.frame(Vec::new(), &[BrowserKey::Rename]);
    screen.idle();
    screen.frame(vec![egui::Event::Text("Warm".into())], &[]);
    let actions = screen.frame(vec![key(egui::Key::Enter)], &[]);
    assert_eq!(
        commands(actions),
        [rename(Item::patch(path("Pad")), "Warm")]
    );
}

#[test]
fn a_patch_menu_trashes_the_patch() {
    let mut screen = Screen::new();
    screen.click("Pad", egui::PointerButton::Secondary, egui::Modifiers::NONE);
    let actions = screen.click("Move to trash", PRIMARY, egui::Modifiers::NONE);
    assert_eq!(
        commands(actions),
        [Command::Trash(vec![Item::patch(path("Pad"))])]
    );
}

#[test]
fn the_menu_of_a_selection_acts_on_all_of_it() {
    let mut screen = Screen::new();
    screen.click("Keys", PRIMARY, egui::Modifiers::COMMAND);
    screen.click("Pad", PRIMARY, egui::Modifiers::COMMAND);
    screen.click("Pad", egui::PointerButton::Secondary, egui::Modifiers::NONE);
    assert!(screen.find("Rename").is_none());
    let actions = screen.click("Duplicate", PRIMARY, egui::Modifiers::NONE);
    assert_eq!(
        commands(actions),
        [Command::Duplicate(vec![path("Keys"), path("Pad")])]
    );
}

#[test]
fn a_folder_menu_renames_the_folder() {
    let mut screen = Screen::new();
    screen.click(
        "Bass",
        egui::PointerButton::Secondary,
        egui::Modifiers::NONE,
    );
    screen.click("Rename", PRIMARY, egui::Modifiers::NONE);
    screen.idle();
    screen.frame(vec![egui::Event::Text("Low".into())], &[]);
    let actions = screen.frame(vec![key(egui::Key::Enter)], &[]);
    assert_eq!(
        commands(actions),
        [rename(Item::folder(path("Bass")), "Low")]
    );
}

#[test]
fn dragging_a_patch_onto_a_folder_moves_it() {
    let mut screen = Screen::new();
    let from = screen.find("Pad").unwrap();
    let to = screen.find("Bass").unwrap();
    screen.frame(vec![moved(from), button(from, PRIMARY, true)], &[]);
    screen.frame(vec![moved(from.lerp(to, 0.5))], &[]);
    screen.frame(vec![moved(to)], &[]);
    let actions = screen.frame(vec![button(to, PRIMARY, false)], &[]);
    assert_eq!(
        commands(actions),
        [Command::Move {
            items: vec![Item::patch(path("Pad"))],
            to: path("Bass"),
        }]
    );
}

const PRIMARY: egui::PointerButton = egui::PointerButton::Primary;

struct Screen {
    ctx: egui::Context,
    browser: Browser,
    snapshot: Snapshot,
    loaded: Option<LibraryPath>,
    modifiers: egui::Modifiers,
    time: f64,
    /// The widgets of the last frame: what each says, and where it is.
    widgets: Vec<(String, egui::Pos2)>,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut screen = Self {
            ctx,
            browser: Browser::default(),
            snapshot: Snapshot::new(vec![path("Bass")], ["Keys", "Pad"].map(path).to_vec()),
            loaded: None,
            modifiers: egui::Modifiers::NONE,
            time: 0.0,
            widgets: Vec::new(),
        };
        screen.idle();
        screen
    }

    fn frame(&mut self, events: Vec<egui::Event>, keys: &[BrowserKey]) -> Vec<BrowserAction> {
        // Short enough that a press and its release still make a click.
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 600.0),
            )),
            time: Some(self.time),
            modifiers: self.modifiers,
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let output = self.ctx.run_ui(input, |ui| {
            actions.extend(
                self.browser
                    .show(ui, &self.snapshot, self.loaded.as_ref(), keys, 0.0),
            );
        });
        if let Some(update) = output.platform_output.accesskit_update {
            self.widgets = update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let text = node.label().or(node.value())?;
                    let bounds = node.bounds()?;
                    let center = egui::pos2(
                        (bounds.x0 + bounds.x1) as f32 / 2.0,
                        (bounds.y0 + bounds.y1) as f32 / 2.0,
                    );
                    Some((text.to_owned(), center))
                })
                .collect();
        }
        actions
    }

    /// Lets menus and fields settle.
    fn idle(&mut self) {
        self.frame(Vec::new(), &[]);
        self.frame(Vec::new(), &[]);
    }

    fn find(&self, text: &str) -> Option<egui::Pos2> {
        self.widgets
            .iter()
            // A menu entry also says its shortcut, after a space.
            .find(|(said, _)| {
                said.strip_prefix(text)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            })
            .map(|&(_, at)| at)
    }

    fn click(
        &mut self,
        text: &str,
        pointer: egui::PointerButton,
        modifiers: egui::Modifiers,
    ) -> Vec<BrowserAction> {
        let at = self
            .find(text)
            .unwrap_or_else(|| panic!("no {text:?} in {:?}", self.widgets));
        // Far enough from the last click not to make a double one.
        self.time += 1.0;
        self.modifiers = modifiers;
        let mut actions = self.frame(vec![moved(at), button(at, pointer, true)], &[]);
        actions.extend(self.frame(vec![button(at, pointer, false)], &[]));
        self.modifiers = egui::Modifiers::NONE;
        self.idle();
        actions
    }
}

fn commands(actions: Vec<BrowserAction>) -> Vec<Command> {
    actions
        .into_iter()
        .filter_map(|action| match action {
            BrowserAction::Manage(command) => Some(command),
            _ => None,
        })
        .collect()
}

fn rename(item: Item, name: &str) -> Command {
    Command::Rename {
        item,
        name: name.into(),
    }
}

fn moved(at: egui::Pos2) -> egui::Event {
    egui::Event::PointerMoved(at)
}

fn button(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn path(text: &str) -> LibraryPath {
    LibraryPath::parse(text).unwrap()
}
