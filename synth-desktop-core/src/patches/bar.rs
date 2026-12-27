//! The Patches bar: the loaded patch, stepping, Save, Init, the history and the
//! browser. [`patch_bar`] draws all of it over a [`PatchDeck`]; the instrument
//! adds its own buttons and says what Init loads. It does not draw the dialogs:
//! call [`PatchDeck::show_dialogs`] for those.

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
/// `interact_size`.
pub fn patch_bar<F, P>(
    ui: &mut egui::Ui,
    deck: &mut PatchDeck<F, P::View>,
    player: &mut P,
    init: impl FnOnce() -> F::Patch,
    extra: impl FnOnce(&mut egui::Ui, &mut P, &F::Patch),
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

                extra(ui, player, &deck.patch);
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
            if let Some(error) = &deck.store.load_error {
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
        match in_place {
            Some(path) => {
                if let Err(err) = deck.store.save(&path, &deck.patch) {
                    eprintln!("Failed to save patch {path}: {err}");
                }
            }
            None => deck.open_save_as(),
        }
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
    use crate::{library::LibraryPath, patches::bar::bar_name};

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
}
