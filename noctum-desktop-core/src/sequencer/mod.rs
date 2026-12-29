//! The pattern sequencer's views: the pattern editor with the list of patterns,
//! and the bar with tempo and transport.
//!
//! An instrument with a sequencer implements [`SequencerHost`] on whatever holds
//! its patterns and plays them, and keeps one [`PatternView`]. [`sequencer_tab`]
//! draws the two. Its keys are taken from the input with [`take_keys`] and
//! [`take_play_key`], before egui sees them, and then done with
//! [`PatternView::handle_key`] and [`play_or_stop`].
//!
//! An instrument without patterns builds its bar of tempo from [`control_bar`],
//! [`tempo_drag`] and [`division_combo`], so that it looks the same.
//!
//! The patterns themselves are [`noctum_core::sequencer`]'s. The host is a
//! generic parameter of the views, so nothing is called through `dyn`.

mod bar;
mod list;
mod picker;
#[cfg(test)]
mod test_host;
mod view;

use std::borrow::Cow;

use eframe::egui;

use noctum_core::{
    ClockDivision,
    control::ModDestinationIndex,
    sequencer::{BankEdit, Pattern, PatternBank, PatternPosition},
};

pub use crate::sequencer::{
    bar::{
        control_bar, division_combo, play_or_stop, sequencer_control_bar, take_play_key, tempo_drag,
    },
    view::{PatternKey, PatternView, take_keys},
};

/// Layers that an instrument can have at most.
pub const MAX_LAYERS: usize = 4;

/// Draws the bar with tempo and transport, and the pattern editor below it.
pub fn sequencer_tab(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    host: &mut impl SequencerHost,
    layer: usize,
) {
    // The list of patterns is below, so the bar needs no picker.
    bar::control_bar_with_picker(ui, view, host, layer, false);
    ui.add_space(8.0);
    view.show(ui, host, layer);
}

/// The patterns of an instrument's layers and what plays them, as the sequencer
/// views see them. A layer is meant by its place in [`Self::layer_names`].
pub trait SequencerHost {
    /// The names of the layers, at least one and at most [`MAX_LAYERS`].
    fn layer_names(&self) -> &'static [&'static str];

    /// The patterns of a layer, in the live patch.
    fn bank(&self, layer: usize) -> &PatternBank;

    /// The same, to edit. Pass on what changes with [`Self::send_edit`].
    fn bank_mut(&mut self, layer: usize) -> &mut PatternBank;

    /// Passes on to what plays the patterns an edit that the bank has already.
    fn send_edit(&mut self, layer: usize, edit: BankEdit);

    /// Brings what plays the patterns from `before` to the bank of now, edit by
    /// edit. Returns `false`, with nothing sent, if that takes too many of them:
    /// [`Self::reload`] is called then.
    fn send_change(&mut self, layer: usize, before: &PatternBank) -> bool;

    /// Sends the whole live patch again. `layer` is the one being edited.
    fn reload(&mut self, layer: usize);

    fn playback(&self, layer: usize) -> SequencerPlaybackStatus;

    /// Starts or stops recording: meanwhile the keys that are played on the
    /// layer are given to the views to write into its pattern.
    fn record(&mut self, layer: usize, recording: bool);

    /// Starts or stops the sequencer of `layer`, and of the layers that play with
    /// it.
    fn run(&mut self, layer: usize, running: bool);

    fn tempo(&self, layer: usize) -> Tempo;

    /// Whether the arpeggiator has the keys of `layer`, so that they cannot start
    /// its selected pattern.
    fn arp_takes_keys(&self, _layer: usize) -> bool {
        false
    }

    /// Sets the BPM, in the patch and in what plays it.
    fn set_bpm(&mut self, layer: usize, bpm: f32);

    /// The step of the arpeggiator, or `None` without one.
    fn arp_division(&self, _layer: usize) -> Option<ClockDivision> {
        None
    }

    /// The hover text of that step.
    fn arp_division_help(&self) -> &'static str {
        "Steps of the arpeggiator. Each row of a pattern has its own rate"
    }

    /// Called only where [`Self::arp_division`] has one.
    fn set_arp_division(&mut self, _layer: usize, _division: ClockDivision) {}

    /// What each note plays on a drum instrument, in the order that a new pattern has
    /// their rows. Empty on one that plays pitches. Such an instrument has
    /// [`PatternView::for_drums`].
    fn drums(&self) -> Vec<Drum> {
        Vec::new()
    }

    /// What to call a pattern that the user gave no name.
    fn unnamed_pattern(&self, pattern: &Pattern) -> &'static str;

    /// What a parameter row can move, in the order of the menu. Without "none",
    /// and without the glide times of other rows, which the views add.
    fn destinations(&self) -> impl Iterator<Item = ModDestinationIndex>;

    /// One of those, or `None` for one that the instrument does not know.
    fn destination(&self, index: ModDestinationIndex) -> Option<Destination>;

    /// How long a step takes to glide to its value with this glide time of a
    /// row, from 0 to 1 and above 0.
    fn glide_seconds(&self, time: f32) -> f32;

    /// A warning about the pattern of a layer, to show beside the transport.
    fn notice(&self, _layer: usize) -> Option<Notice> {
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SequencerPlaybackStatus {
    pub running: bool,
    /// Where the layer's pattern plays, while it does.
    pub pattern: Option<PatternPosition>,
    /// Keys are recorded into the layer's pattern.
    pub recording: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo {
    pub bpm: f32,
    /// The BPM is that of a MIDI clock, and not the user's to change.
    pub follows_clock: bool,
}

/// What a note plays that is not a pitch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drum {
    pub note: u8,
    pub name: String,
}

/// Something that a parameter row can move.
#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub name: Cow<'static, str>,
    /// By how much a row at full amount and value moves it, if it is a pitch.
    pub semitones: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: &'static str,
    /// Its hover text.
    pub explanation: String,
}
