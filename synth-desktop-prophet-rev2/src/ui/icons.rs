//! The icons on the buttons of the pattern editor, drawn with lines.

use eframe::egui::{self, Color32, CornerRadius, Rect, Stroke, StrokeKind, vec2};

/// Width of a button with only an icon.
pub(super) const ICON_WIDTH: f32 = 26.0;
const ICON_SIZE: f32 = 14.0;

#[derive(Debug, Clone, Copy)]
pub(super) enum Icon {
    Rename,
    Copy,
    Paste,
    Duplicate,
    Remove,
    Note,
    Parameter,
    Gate,
}

/// A button with only an icon.
pub(super) fn icon_button(ui: &mut egui::Ui, icon: Icon, enabled: bool) -> egui::Response {
    let button = egui::Button::new("").min_size(vec2(ICON_WIDTH, 0.0));
    let response = ui.add_enabled(enabled, button);
    let mut color = ui.style().interact(&response).fg_stroke.color;
    if !enabled {
        color = color.gamma_multiply(0.4);
    }
    paint_icon(ui.painter(), icon, response.rect.center(), color);
    response
}

/// An entry of a menu, with an icon before its name.
pub(super) fn menu_item(
    ui: &mut egui::Ui,
    icon: Icon,
    name: &str,
    enabled: bool,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let place = egui::Id::new("icon");
        let space = egui::Atom::custom(place, vec2(ICON_SIZE, ICON_SIZE));
        let button = egui::Button::new((space, name)).atom_ui(ui);
        if let Some(rect) = button.rect(place) {
            let color = ui.style().interact(&button.response).fg_stroke.color;
            paint_icon(ui.painter(), icon, rect.center(), color);
        }
        button.response
    })
    .inner
}

/// Draws an icon of about 14 points around `center`. The fonts have none for
/// these that look alike.
fn paint_icon(painter: &egui::Painter, icon: Icon, center: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.2_f32, color);
    let sheet = |x: f32, y: f32| Rect::from_center_size(center + vec2(x, y), vec2(8.0, 10.0));
    let outline = |rect: Rect| {
        painter.rect_stroke(rect, CornerRadius::same(1), stroke, StrokeKind::Middle);
    };
    let line = |from: egui::Vec2, to: egui::Vec2| {
        painter.line_segment([center + from, center + to], stroke);
    };
    // The visible edges of a sheet behind the one in front.
    let behind = || {
        line(vec2(-6.0, 4.0), vec2(-6.0, -6.5));
        line(vec2(-6.0, -6.5), vec2(2.0, -6.5));
    };
    match icon {
        // A pencil, its point at the bottom left.
        Icon::Rename => {
            line(vec2(-5.5, 5.5), vec2(-4.5, 1.5));
            line(vec2(-4.5, 1.5), vec2(2.5, -5.5));
            line(vec2(2.5, -5.5), vec2(5.5, -2.5));
            line(vec2(5.5, -2.5), vec2(-1.5, 4.5));
            line(vec2(-1.5, 4.5), vec2(-5.5, 5.5));
            line(vec2(0.5, -3.5), vec2(3.5, -0.5));
        }
        Icon::Copy => {
            behind();
            outline(sheet(1.5, 1.5));
        }
        Icon::Duplicate => {
            behind();
            outline(sheet(1.5, 1.5));
            line(vec2(-0.5, 1.5), vec2(3.5, 1.5));
            line(vec2(1.5, -0.5), vec2(1.5, 3.5));
        }
        Icon::Paste => {
            outline(Rect::from_center_size(
                center + vec2(0.0, 0.5),
                vec2(10.0, 12.0),
            ));
            let clip = Rect::from_center_size(center + vec2(0.0, -5.5), vec2(5.0, 3.0));
            painter.rect_filled(clip, CornerRadius::same(1), color);
            line(vec2(-2.5, 0.0), vec2(2.5, 0.0));
            line(vec2(-2.5, 3.0), vec2(2.5, 3.0));
        }
        Icon::Remove => {
            line(vec2(-6.0, -4.0), vec2(6.0, -4.0));
            line(vec2(-2.0, -6.5), vec2(2.0, -6.5));
            line(vec2(-4.5, -4.0), vec2(-3.5, 6.5));
            line(vec2(4.5, -4.0), vec2(3.5, 6.5));
            line(vec2(-3.5, 6.5), vec2(3.5, 6.5));
            line(vec2(-1.3, -1.5), vec2(-1.3, 4.0));
            line(vec2(1.3, -1.5), vec2(1.3, 4.0));
        }
        Icon::Note => {
            painter.circle_filled(center + vec2(-2.0, 4.5), 2.6, color);
            line(vec2(0.4, 4.5), vec2(0.4, -6.0));
            line(vec2(0.4, -6.0), vec2(4.5, -2.5));
        }
        // A knob, turned to the right.
        Icon::Parameter => {
            painter.circle_stroke(center, 5.5, stroke);
            line(vec2(0.0, 0.0), vec2(3.6, -3.6));
        }
        // A signal that goes up for a while.
        Icon::Gate => {
            line(vec2(-6.5, 4.5), vec2(-3.0, 4.5));
            line(vec2(-3.0, 4.5), vec2(-3.0, -4.5));
            line(vec2(-3.0, -4.5), vec2(3.0, -4.5));
            line(vec2(3.0, -4.5), vec2(3.0, 4.5));
            line(vec2(3.0, 4.5), vec2(6.5, 4.5));
        }
    }
}
