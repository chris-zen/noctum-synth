//! The Patches bar: the loaded patch, stepping, Save, Init, the history and the
//! browser. [`patch_bar`] draws all of it over a [`PatchDeck`]; the instrument
//! adds its own buttons and says what Init loads. It does not draw the dialogs:
//! call [`PatchDeck::show_dialogs`] for those.
//!
//! Under its buttons the bar says why the last thing did not work, from the
//! store's `last_error`.

use eframe::egui;

use crate::{
    library::LibraryPath,
    patches::{PatchFormat, PatchPlayer, deck::PatchDeck},
};

const MODIFIED_SUFFIX: &str = " *";
const PATCH_NAME_WIDTH: f32 = 300.0;
const PATCH_TITLE_WIDTH: f32 = 58.0;
const FRAME_MARGIN_X: i8 = 10;
const FRAME_MARGIN_Y: i8 = 8;
const UNSAVED_NAME: &str = "Unsaved";

/// The bar in its frame, with the browser and the history list under it while
/// they are open.
///
/// `init` gives the patch that Init loads. `extra` draws the instrument's own
/// buttons, between Init and History; they are as tall as egui's
/// `interact_size`. It returns `Some` once one of them was used, with what to
/// tell the user if that failed.
pub fn patch_bar<F, P>(
    ui: &mut egui::Ui,
    deck: &mut PatchDeck<F, P::View>,
    player: &mut P,
    init: impl FnOnce() -> F::Patch,
    extra: impl FnOnce(&mut egui::Ui, &mut P, &F::Patch) -> Option<Result<(), String>>,
) where
    F: PatchFormat,
    P: PatchPlayer<F::Patch>,
{
    let available_width = ui.available_width();
    let was_browsing = deck.is_browsing();
    deck.apply_browser_shortcut(player);
    // The browser reaches down to the frame's border.
    let mut margin = egui::Margin::symmetric(FRAME_MARGIN_X, FRAME_MARGIN_Y);
    if deck.is_browsing() {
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

                let has_patches = !deck.store.snapshot().patches().is_empty();
                let previous = ui.add_enabled(has_patches, button("◀"));
                if previous.on_hover_text("Previous patch").clicked() {
                    deck.step(player, -1);
                }
                if patch_name(ui, deck, row_height).clicked() {
                    deck.toggle_browser(player);
                }
                let next = ui.add_enabled(has_patches, button("▶"));
                if next.on_hover_text("Next patch").clicked() {
                    deck.step(player, 1);
                }
                ui.separator();

                save_buttons(ui, deck, row_height);
                if ui
                    .add(button("Init"))
                    .on_hover_text("Start from the init sound")
                    .clicked()
                {
                    deck.init(player, init());
                }
                ui.separator();

                if let Some(result) = extra(ui, player, &deck.patch) {
                    deck.store.last_error = result.err();
                }
                let history_button = ui
                    .add(egui::Button::new("History").selected(deck.history_open))
                    .on_hover_text("Earlier states of the program, yours and the AI's");
                if history_button.clicked() {
                    deck.history_open = !deck.history_open;
                    if deck.history_open {
                        deck.keep_browsed();
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let open = deck.is_browsing();
                    let icon = if open { "⏶" } else { "⏷" };
                    if ui
                        .add(button(icon).selected(open))
                        .on_hover_text("Browse patches. Enter keeps the pick, Esc goes back")
                        .clicked()
                    {
                        deck.toggle_browser(player);
                    }
                });
            });
            if let Some(error) = &deck.store.last_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            // The history and the browser share the room; the last asked for wins.
            if deck.is_browsing() && !was_browsing {
                deck.history_open = false;
            }
            deck.show_browser(ui, player, f32::from(FRAME_MARGIN_X));
            if deck.history_open {
                deck.show_history(ui, player);
            }
        });
}

/// The loaded patch and where it is; clicking it opens the browser.
fn patch_name<F: PatchFormat, V>(
    ui: &mut egui::Ui,
    deck: &PatchDeck<F, V>,
    row_height: f32,
) -> egui::Response {
    let loaded = deck.store.loaded_path();
    let mut text = match &loaded {
        Some(path) => bar_name(path),
        None => match F::title(&deck.patch).trim() {
            "" => UNSAVED_NAME.to_owned(),
            name => name.to_owned(),
        },
    };
    if deck.store.is_modified(&deck.patch) {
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

fn save_buttons<F: PatchFormat, V>(ui: &mut egui::Ui, deck: &mut PatchDeck<F, V>, row_height: f32) {
    let in_place = deck.store.save_in_place();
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
        deck.save();
    }
    if ui
        .add(egui::Button::new("Save As…").min_size(size))
        .clicked()
    {
        deck.open_save_as();
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use tempfile::TempDir;

    use crate::{
        library::LibraryPath,
        patches::{
            bar::{bar_name, patch_bar},
            deck::PatchDeck,
            test_patches::{Recorder, TestPatch, TestPatches, deck},
        },
    };

    #[test]
    fn the_bar_shows_the_top_folder_and_the_name() {
        let shown = |path| bar_name(&LibraryPath::parse(path).unwrap());
        assert_eq!(shown("Pad"), "Pad");
        assert_eq!(shown("Bass/Deep"), "Bass › Deep");
        assert_eq!(
            shown("Factory/Synth/Bank 1/F1-001-Pad"),
            "Factory › … › F1-001-Pad"
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_into_a_folder_that_cannot_be_written_says_so_in_the_bar() {
        use std::{fs, os::unix::fs::PermissionsExt};

        use crate::library::ItemKind;

        let mut bar = Bar::new();
        let path = LibraryPath::parse("Locked/Pad").unwrap();
        bar.deck.store.save(&path, &TestPatch::default()).unwrap();
        let library = &bar.deck.store.library;
        let file = library.file_path(ItemKind::Patch, &path);
        let folder = library.file_path(ItemKind::Folder, &path.parent());
        let written = fs::read_to_string(&file).unwrap();
        bar.deck.patch.cutoff = 300.0;

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
        bar.click("Save");
        // Restored before any assert, so that the folder can always be removed.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();

        let told = format!(
            "Could not save {}: the app is not allowed to write there",
            file.display()
        );
        assert!(bar.shows(&told), "{:?}", bar.deck.store.last_error);
        assert!(bar.deck.store.is_modified(&bar.deck.patch));
        assert_eq!(fs::read_to_string(&file).unwrap(), written);

        bar.click("Save");
        assert!(!bar.shows(&told));
        assert!(!bar.deck.store.is_modified(&bar.deck.patch));
    }

    #[test]
    fn what_an_instrument_button_reports_stays_until_a_load() {
        let mut bar = Bar::new();
        bar.click("Extra");
        assert!(bar.shows(FAILURE));
        bar.frame(Vec::new());
        assert!(bar.shows(FAILURE));

        bar.click("▶");
        assert!(!bar.shows(FAILURE));
    }

    #[test]
    fn init_loads_what_the_instrument_gives() {
        let mut bar = Bar::new();
        bar.deck.patch.cutoff = 300.0;
        bar.click("Init");
        assert_eq!(bar.deck.patch.cutoff, INIT_CUTOFF);
        assert_eq!(bar.player.calls, ["play 100", "send 100"]);
    }

    const FAILURE: &str = "Could not reach it";
    const INIT_CUTOFF: f32 = 100.0;

    /// The bar in a window that is not there, with one button of an instrument
    /// that always fails.
    struct Bar {
        _root: TempDir,
        ctx: egui::Context,
        deck: PatchDeck<TestPatches, u8>,
        player: Recorder,
        /// What the last frame painted, and where.
        texts: Vec<(String, egui::Pos2)>,
    }

    impl Bar {
        fn new() -> Self {
            let (root, deck) = deck();
            let mut bar = Self {
                _root: root,
                ctx: egui::Context::default(),
                deck,
                player: Recorder::new(0),
                texts: Vec::new(),
            };
            bar.frame(Vec::new());
            bar
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let size = egui::vec2(1300.0, 600.0);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let output = self.ctx.run_ui(input, |ui| {
                patch_bar(
                    ui,
                    &mut self.deck,
                    &mut self.player,
                    || TestPatch {
                        cutoff: INIT_CUTOFF,
                        ..TestPatch::default()
                    },
                    |ui, _, _| {
                        let clicked = ui.button("Extra").clicked();
                        clicked.then(|| Err(FAILURE.to_owned()))
                    },
                );
            });
            self.texts.clear();
            for clipped in output.shapes {
                if let egui::Shape::Text(text) = clipped.shape {
                    let area = text.galley.rect.translate(text.pos.to_vec2());
                    self.texts
                        .push((text.galley.text().to_owned(), area.center()));
                }
            }
        }

        fn click(&mut self, label: &str) {
            let (_, pos) = self
                .texts
                .iter()
                .find(|(text, _)| text == label)
                .unwrap_or_else(|| panic!("{label:?} is not drawn"));
            let pos = *pos;
            for pressed in [true, false] {
                self.frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            self.frame(vec![egui::Event::PointerGone]);
        }

        fn shows(&self, wanted: &str) -> bool {
            self.texts.iter().any(|(text, _)| text == wanted)
        }
    }
}
