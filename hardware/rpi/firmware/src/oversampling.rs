//! The filter oversampling the engine renders with: Off unless the player
//! chose otherwise, so the engine's own `Auto` never runs on the board.
//!
//! The settings page selects it and the audio thread sends it to the engine.
//! `NOCTUM_FILTER_OVERSAMPLING` (`off`, `x2`, `x4`) overrides the page.

use std::sync::atomic::{AtomicU8, Ordering};

use noctum_core::dsp::FilterOversampling;

/// What the settings page offers, in its order.
pub const CHOICES: [FilterOversampling; 3] = [
    FilterOversampling::Off,
    FilterOversampling::X2,
    FilterOversampling::X4,
];

static SELECTED: AtomicU8 = AtomicU8::new(0);

pub fn name(value: FilterOversampling) -> &'static str {
    match value {
        FilterOversampling::Off => "off",
        FilterOversampling::Auto => "auto",
        FilterOversampling::X2 => "x2",
        FilterOversampling::X4 => "x4",
    }
}

/// One of the [`CHOICES`], by its name.
pub fn parse(text: &str) -> Option<FilterOversampling> {
    CHOICES
        .into_iter()
        .find(|&value| name(value).eq_ignore_ascii_case(text.trim()))
}

pub fn index(value: FilterOversampling) -> usize {
    CHOICES
        .iter()
        .position(|&choice| choice == value)
        .unwrap_or(0)
}

pub fn from_env() -> Option<FilterOversampling> {
    let text = std::env::var("NOCTUM_FILTER_OVERSAMPLING").ok()?;
    let value = parse(&text);
    if value.is_none() && !text.is_empty() {
        eprintln!("noctum: NOCTUM_FILTER_OVERSAMPLING={text} is not off, x2 or x4; ignored");
    }
    value
}

pub fn select(value: FilterOversampling) {
    SELECTED.store(index(value) as u8, Ordering::Relaxed);
}

pub fn selected() -> FilterOversampling {
    CHOICES[usize::from(SELECTED.load(Ordering::Relaxed)).min(CHOICES.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_read_back() {
        for value in CHOICES {
            assert_eq!(parse(name(value)), Some(value));
        }
        assert_eq!(parse("X4"), Some(FilterOversampling::X4));
        assert_eq!(parse("auto"), None);
    }
}
