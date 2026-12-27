//! Colours by role, so that a part of a panel or a plot looks the same in every
//! instrument.
//!
//! Ask for a colour by what it says, with the `ui.visuals()` of the place that
//! draws it, instead of writing a number there. The roles of the pattern editor
//! differ between the light and the dark theme. The others have the same value in
//! both for now; taking the visuals lets them differ without a change in the
//! callers. Selection, warnings and errors are egui's own colours in `Visuals`.

use eframe::egui::{Color32, Visuals};

/// A part that is in use but not selected.
pub fn active(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(0, 55, 90)
}

/// A service that is up.
pub fn running(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(80, 180, 100)
}

/// A device or service that cannot be used, and warnings about access to it.
pub fn unavailable(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(220, 80, 80)
}

/// The fill of an Apply button while changes are waiting.
pub fn apply(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(40, 100, 180)
}

pub fn plot_background(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(20, 20, 24)
}

pub fn plot_grid(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(50, 50, 58)
}

pub fn plot_label(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(120, 120, 130)
}

pub fn input_left(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(255, 150, 45)
}

pub fn input_right(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(255, 205, 80)
}

pub fn output_left(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(80, 205, 255)
}

pub fn output_right(_visuals: &Visuals) -> Color32 {
    Color32::from_rgb(80, 125, 255)
}

/// The bar of a note in the pattern editor, as high as its velocity.
pub fn note(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x5f, 0xb0, 0xe6),
        Color32::from_rgb(0x5f, 0xb0, 0xe6),
    )
}

/// The whole length of a note, behind its bar.
pub fn note_shade(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x2c, 0x56, 0x73),
        Color32::from_rgb(0xc2, 0xde, 0xf2),
    )
}

/// The bar of the note, or of the value, that plays.
pub fn note_playing(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0xf4, 0xf4, 0xf4),
        Color32::from_rgb(0xf2, 0x9e, 0x2e),
    )
}

/// Text and marks on a note.
pub fn note_ink(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x10, 0x14, 0x18),
        Color32::from_rgb(0x10, 0x14, 0x18),
    )
}

/// The values of a parameter row.
pub fn param(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0xbb, 0xa2, 0xee),
        Color32::from_rgb(0x8b, 0x6f, 0xd6),
    )
}

/// A step of a parameter row that is on, behind its value.
pub fn param_shade(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x4a, 0x3d, 0x6b),
        Color32::from_rgb(0xde, 0xd5, 0xf6),
    )
}

/// The line of value 0 of a parameter row.
pub fn param_zero(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0x58), Color32::from_gray(0x98))
}

/// A step of every other beat, to count by.
pub fn step_on_beat(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0x33), Color32::from_gray(0xd6))
}

pub fn step_off_beat(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0x29), Color32::from_gray(0xe4))
}

/// The step that plays.
pub fn step_playing(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0x68), Color32::from_gray(0xa8))
}

/// Behind the name of a pattern row.
pub fn row_header(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0x2b), Color32::from_gray(0xe4))
}

/// Behind the name of the row with the cursor.
pub fn row_selected(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x00, 0x5c, 0x80),
        Color32::from_rgb(0xa9, 0xd4, 0xee),
    )
}

/// The fill of the mute button of a muted row.
pub fn row_muted(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0xe4), Color32::from_gray(0x38))
}

pub fn row_muted_text(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x10, 0x14, 0x18),
        Color32::from_gray(0xf0),
    )
}

/// The record button while it records.
pub fn recording(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0xa0, 0x20, 0x20),
        Color32::from_rgb(0xa0, 0x20, 0x20),
    )
}

/// Text in the pattern grid, and the line where its loop ends.
pub fn grid_text(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0xe4), Color32::from_gray(0x1e))
}

/// Numbers and other lesser text of the grid.
pub fn grid_faint_text(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0xb0), Color32::from_gray(0x50))
}

pub fn bar_line(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0xb0), Color32::from_gray(0x50))
}

pub fn beat_line(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::from_gray(0x88), Color32::from_gray(0x80))
}

/// The name of a row whose note is not in the scale.
pub fn outside_scale(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0xe8, 0xa0, 0x60),
        Color32::from_rgb(0x9c, 0x4a, 0x0a),
    )
}

/// The outline of the step at the cursor, and where the pattern plays.
pub fn cursor(visuals: &Visuals) -> Color32 {
    by_theme(visuals, Color32::WHITE, Color32::from_gray(0x10))
}

/// Where something that is dragged would go.
pub fn drop_mark(visuals: &Visuals) -> Color32 {
    by_theme(
        visuals,
        Color32::from_rgb(0x5f, 0xb0, 0xe6),
        Color32::from_rgb(0x1f, 0x6f, 0xa8),
    )
}

fn by_theme(visuals: &Visuals, dark: Color32, light: Color32) -> Color32 {
    if visuals.dark_mode { dark } else { light }
}
