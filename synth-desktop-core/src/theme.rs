//! Colours by role, so that a part of a panel or a plot looks the same in every
//! instrument.
//!
//! Ask for a colour by what it says, with the `ui.visuals()` of the place that
//! draws it, instead of writing a number there. Most roles have the same value
//! in the light and the dark theme for now; taking the visuals lets them differ
//! without a change in the callers. Selection, warnings and errors are egui's
//! own colours in `Visuals`.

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
