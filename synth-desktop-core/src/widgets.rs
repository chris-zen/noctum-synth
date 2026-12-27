//! Knobs and buttons that any instrument panel can use. They know nothing of
//! parameters or engines: a caller reacts to the returned change.

pub mod dial;
pub mod discrete;
pub mod log_hz;
pub mod master;
pub mod note;
pub mod toggle;
pub mod units;

use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
};
use egui_knob::{Knob, KnobStyle};

pub const KNOB_SIZE: f32 = 32.0;
pub const KNOB_FONT_SIZE: f32 = 11.0;
pub const KNOB_SWEEP_START: f32 = 1.0 / 12.0;
pub const KNOB_SWEEP_RANGE: f32 = 10.0 / 12.0;
pub const KNOB_LABEL_OVERLAP: f32 = -6.0;
pub const KNOB_EDIT_WIDTH: f32 = 64.0;
pub const KNOB_EDIT_MARGIN: egui::Margin = egui::Margin::symmetric(4, 2);

/// A knob with its label and a value readout that can be typed into. Returns
/// whether `value` changed. `display_offset` is subtracted from what the
/// readout shows.
#[allow(clippy::too_many_arguments)]
pub fn knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    display_offset: f32,
    edit_id: egui::Id,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let mut knob_value = *value;
    let format_fn = format_knob_value(min - display_offset, max - display_offset);

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut knob_value, min, max, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    if response.changed() {
        *value = knob_value;
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);

    let edited = knob_value_edit(
        ui,
        edit_id,
        value,
        min,
        max,
        display_offset,
        &format_fn,
        font_id,
        text_color,
    );

    edited || response.changed()
}

/// Like [`knob`], with the label, readout and parsing of the caller.
#[allow(clippy::too_many_arguments)]
pub fn knob_custom(
    ui: &mut egui::Ui,
    label: &impl Fn() -> String,
    display: &impl Fn(f32) -> String,
    parse: &impl Fn(&str, f32) -> Option<f32>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    edit_id: egui::Id,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let mut knob_value = *value;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut knob_value, min, max, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    if response.changed() {
        *value = knob_value;
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label())
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let current = *value;
    let edited = knob_text_edit(
        ui,
        edit_id,
        value,
        min,
        max,
        display,
        |text| parse(text, current),
        egui::FontId::proportional(KNOB_FONT_SIZE),
        text_color,
        KNOB_EDIT_WIDTH,
        KNOB_EDIT_MARGIN,
    );

    edited || response.changed()
}

pub fn framed_selectable<'a>(
    ui: &mut egui::Ui,
    selected: bool,
    label: impl egui::IntoAtoms<'a>,
) -> egui::Response {
    ui.add(egui::Button::selectable(selected, label).frame_when_inactive(true))
}

pub fn framed_selectable_sized<'a>(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    selected: bool,
    label: impl egui::IntoAtoms<'a>,
) -> egui::Response {
    ui.add_sized(
        size,
        egui::Button::selectable(selected, label).frame_when_inactive(true),
    )
}

/// A value readout that can be typed into. Entering it selects the whole value,
/// so typing replaces it. The typed text is applied once the field no longer has
/// focus, and only if it differs from the readout, so a
/// click alone does not round the value.
///
/// `Response::lost_focus` is not enough: egui does not report it to a field
/// when the click goes to one drawn after it.
#[allow(clippy::too_many_arguments)]
pub fn knob_text_edit(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    value: &mut f32,
    min: f32,
    max: f32,
    format: impl Fn(f32) -> String,
    parse: impl Fn(&str) -> Option<f32>,
    font_id: egui::FontId,
    text_color: egui::Color32,
    width: f32,
    margin: egui::Margin,
) -> bool {
    // The text typed so far, with the pass that kept it, and whether the value
    // is still to be selected. An older pass belongs to a field that was closed
    // while it had focus, and is dropped.
    let pass = ui.ctx().cumulative_pass_nr();
    let typed = ui
        .data(|data| data.get_temp::<(u64, String, bool)>(edit_id))
        .filter(|(kept, ..)| kept + 1 >= pass);
    let select_pending = typed.as_ref().is_none_or(|(.., pending)| *pending);
    let mut edit_text = typed.map_or_else(|| format(*value), |(_, text, _)| text);

    let edit_response = ui.add(
        egui::TextEdit::singleline(&mut edit_text)
            .id(edit_id)
            .font(font_id)
            .desired_width(width)
            .margin(margin)
            .horizontal_align(egui::Align::Center)
            .vertical_align(egui::Align::Center)
            .frame(egui::Frame::NONE)
            .text_color(text_color),
    );

    if edit_response.has_focus() {
        // Only on release: while the button is down, egui moves the cursor to
        // the pointer.
        let select_now = select_pending && !ui.input(|input| input.pointer.any_down());
        if select_now {
            select_all_unless_dragged(ui.ctx(), edit_id, &edit_text);
        }
        let pending = select_pending && !select_now;
        ui.data_mut(|data| data.insert_temp(edit_id, (pass, edit_text, pending)));
        return false;
    }
    ui.data_mut(|data| data.remove::<(u64, String, bool)>(edit_id));

    if edit_text == format(*value) {
        return false;
    }
    let Some(parsed) = parse(&edit_text).filter(|parsed| parsed.is_finite()) else {
        return false;
    };
    let clamped = parsed.clamp(min, max);
    let changed = (*value - clamped).abs() > f32::EPSILON;
    if changed {
        *value = clamped;
    }
    changed
}

/// Selects the whole text, unless a drag already selected part of it.
fn select_all_unless_dragged(ctx: &egui::Context, edit_id: egui::Id, text: &str) {
    let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) else {
        return;
    };
    if state
        .cursor
        .char_range()
        .is_none_or(|range| range.is_empty())
    {
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(text.chars().count()),
        )));
        state.store(ctx, edit_id);
    }
}

pub fn format_knob_value(min: f32, max: f32) -> impl Fn(f32) -> String + 'static {
    move |value| {
        if min < 0.0 && max <= 1.0 {
            format!("{value:+.2}")
        } else if max >= 16.0 {
            format!("{value:.0}")
        } else {
            format!("{value:.2}")
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn knob_value_edit(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    value: &mut f32,
    min: f32,
    max: f32,
    display_offset: f32,
    format: impl Fn(f32) -> String,
    font_id: egui::FontId,
    text_color: egui::Color32,
) -> bool {
    knob_text_edit(
        ui,
        edit_id,
        value,
        min,
        max,
        |value| format(value - display_offset),
        |text| Some(text.trim().parse::<f32>().ok()? + display_offset),
        font_id,
        text_color,
        KNOB_EDIT_WIDTH,
        KNOB_EDIT_MARGIN,
    )
}
