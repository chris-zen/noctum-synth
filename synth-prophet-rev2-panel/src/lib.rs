//! Noctum's Prophet Rev2 front panel UI, without the hardware.
//!
//! What any instrument's panel needs is in `synth_panel`, and shows here under
//! the paths it has always had. This crate says what is the Rev2's own, in
//! [`Rev2Ui`](ui::nav::Rev2Ui): the pages, and the views of the layers, the mod
//! matrix and the sequencer.
//!
//! The panel (in [`ui`]) takes [`Input`](ui::nav::Input)s and the synth's state, and draws on
//! any [`DrawTarget`](embedded_graphics::draw_target::DrawTarget) of 320x240
//! RGB565. A project drives it through [`Panel`](ui::panel::Panel) and implements:
//!
//! - its inputs: it reports [`Input`](ui::nav::Input)s, from encoders with
//!   [`encoders::Decoder`] or from anything else;
//! - [`Host`](ui::host::Host): what carries out what the panel asks for;
//! - the screen: it draws the status bar and the [`Frame`](ui::views::frame::Frame)
//!   and sends the pixels;
//! - program names: it answers [`Panel::missing_name`](ui::panel::Panel::missing_name);
//! - the audio side: it writes [`UiStatus`](ui::status::UiStatus) and fills the
//!   [`PatchMirror`](ui::mirror::PatchMirror) through a [`Feed`](ui::mirror::Feed).
//!
//! The panel keeps no clock: call [`Panel::tick`](ui::panel::Panel::tick) every
//! [`REFRESH_MILLIS`](ui::panel::REFRESH_MILLIS).

#![no_std]

pub mod ui;

pub use synth_panel::encoders;

pub use ui::{
    SCREEN_HEIGHT, SCREEN_WIDTH, host::Host, mirror::PatchMirror, panel::Panel, status::UiStatus,
};
