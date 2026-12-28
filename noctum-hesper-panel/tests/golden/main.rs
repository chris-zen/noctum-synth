//! What the panel draws and does, pinned by hashes.
//!
//! The files beside this one hold a line for each picture or stretch of inputs,
//! with a hash of every pixel. They were recorded before the drawing moved to
//! `noctum-panel`: a line that differs after a move is a bug in the move. Only the
//! panel's public API is used, so that moving code inside it changes nothing here.
//!
//! After a change of the panel that is meant to be seen, run with
//! `UPDATE_GOLDEN=1` to write the files again.

mod ledger;
mod screens;
#[cfg(feature = "settings")]
mod settings;
mod stage;
mod walk;
