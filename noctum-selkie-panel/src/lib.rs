//! Selkie's front panel UI, without the hardware.
//!
//! What any instrument's panel needs is in `noctum_panel`. This crate says what is
//! Selkie's own, in [`SelkieUi`]: the pages, the drawing of each exciter and
//! resonator, and the mod matrix.
//!
//! A project drives it through [`Panel`]:
//!
//! - it reports [`Input`]s, from encoders with
//!   [`Decoder`](noctum_panel::encoders::Decoder) or from anything else;
//! - it implements [`Host`], which carries out what the panel asks for;
//! - its audio task hands the playing patch over with a [`Feed`] into a
//!   [`PatchMirror`], and keeps a [`UiStatus`].

#![no_std]

mod drawings;
mod graph;
mod knobs;
mod matrix;
mod mirror;
mod pages;
mod panel;
mod programs;
mod ui;

pub use graph::Graph;
pub use matrix::MatrixScreen;
pub use mirror::{Feed, PatchMirror, Snapshot};
pub use noctum_panel::{Host, UiStatus, nav::Input, views::status_bar::StatusBar};
pub use panel::{Buffers, Frame, Panel, REFRESH_MILLIS};
pub use ui::{OwnView, SelkieUi};
