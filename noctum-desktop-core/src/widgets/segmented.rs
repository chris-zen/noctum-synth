//! Buttons joined into one control, which is rounded only at its two ends.

use eframe::egui::{self, CornerRadius};

/// Space between the buttons of one control.
const GAP: f32 = 1.0;

/// `button` as the one at `index` of `count` that lie side by side, from the left.
pub fn segment<'a>(
    ui: &egui::Ui,
    button: egui::Button<'a>,
    index: usize,
    count: usize,
) -> egui::Button<'a> {
    let round = ui.visuals().widgets.inactive.corner_radius;
    let mut radius = CornerRadius::ZERO;
    if index == 0 {
        (radius.nw, radius.sw) = (round.nw, round.sw);
    }
    if index + 1 == count {
        (radius.ne, radius.se) = (round.ne, round.se);
    }
    button.frame_when_inactive(true).corner_radius(radius)
}

/// The same for buttons one under the other, from the top.
pub fn stacked_segment<'a>(
    ui: &egui::Ui,
    button: egui::Button<'a>,
    index: usize,
    count: usize,
) -> egui::Button<'a> {
    let round = ui.visuals().widgets.inactive.corner_radius;
    let mut radius = CornerRadius::ZERO;
    if index == 0 {
        (radius.nw, radius.ne) = (round.nw, round.ne);
    }
    if index + 1 == count {
        (radius.sw, radius.se) = (round.sw, round.se);
    }
    button.frame_when_inactive(true).corner_radius(radius)
}

/// Has the buttons that `add_contents` puts into the layout of `ui` lie close
/// together. It adds no layout of its own, so that a wrapping one stays whole.
pub fn segmented<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
    let result = add_contents(ui);
    ui.spacing_mut().item_spacing = spacing;
    // The last button left only the small gap before what follows.
    let layout = ui.layout();
    let rest = if layout.is_horizontal() {
        spacing.x
    } else {
        spacing.y
    } - GAP;
    ui.add_space(rest.max(0.0));
    result
}
