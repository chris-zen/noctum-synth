//! What the encoders change, and what the screen shows for it.
//!
//! [`Panel`] is what a project drives. It runs a [`Nav`], the state machine, for
//! an instrument that implements [`InstrumentUi`].

pub mod action;
pub mod column;
pub mod format;
pub mod input;
pub mod instrument;
pub mod page;
pub mod panel;
pub mod patches;
#[cfg(feature = "settings")]
pub mod settings;
mod shell;
#[cfg(test)]
mod tests;
pub mod values;

pub use action::{Action, Actions};
pub use input::Input;
pub use instrument::{Edit, InstrumentUi, Shortcut, ViewId, ViewList};
pub use panel::Panel;
pub use shell::{Buffers, Nav};

use heapless::String;

/// `at` moved by `detents` within `count` entries.
pub fn stepped(at: usize, detents: i8, count: usize) -> usize {
    at.saturating_add_signed(isize::from(detents))
        .min(count.saturating_sub(1))
}

/// As much of `text` as there is room for, cut at a letter boundary.
fn fit<const N: usize>(text: &str) -> String<N> {
    let mut kept = String::new();
    for letter in text.chars() {
        if kept.push(letter).is_err() {
            break;
        }
    }
    kept
}
