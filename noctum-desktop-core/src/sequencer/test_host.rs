//! A host with no instrument behind it, for the tests of the views.

use noctum_core::{
    control::ModDestinationIndex,
    sequencer::{BankEdit, Pattern, PatternBank},
};

use crate::sequencer::{Destination, Drum, SequencerHost, SequencerPlaybackStatus, Tempo};

pub const CUTOFF: ModDestinationIndex = ModDestinationIndex(1);
/// A pitch, which a full row moves by [`PITCH_SEMITONES`].
pub const PITCH: ModDestinationIndex = ModDestinationIndex(2);
pub const PAN: ModDestinationIndex = ModDestinationIndex(3);

const PITCH_SEMITONES: f32 = 62.5;

/// Two layers, and what the views asked for.
#[derive(Default)]
pub struct FakeHost {
    pub banks: [PatternBank; 2],
    /// What plays them, from what was sent.
    pub played: [PatternBank; 2],
    /// What the views see as playing and recording.
    pub playback: [SequencerPlaybackStatus; 2],
    /// Take every change for too large to send by edits.
    pub refuses_changes: bool,
    pub reloaded: Vec<usize>,
    /// How many edits were sent.
    pub sent: usize,
    pub recorded: Vec<(usize, bool)>,
    pub run: Vec<(usize, bool)>,
    pub drums: Vec<Drum>,
}

impl SequencerHost for FakeHost {
    fn layer_names(&self) -> &'static [&'static str] {
        &["A", "B"]
    }

    fn bank(&self, layer: usize) -> &PatternBank {
        &self.banks[layer]
    }

    fn bank_mut(&mut self, layer: usize) -> &mut PatternBank {
        &mut self.banks[layer]
    }

    fn send_edit(&mut self, layer: usize, edit: BankEdit) {
        self.sent += 1;
        self.played[layer].apply(edit);
    }

    fn send_change(&mut self, layer: usize, before: &PatternBank) -> bool {
        if self.refuses_changes {
            return false;
        }
        let played = &mut self.played[layer];
        before.edits_to(&self.banks[layer], |edit| {
            played.apply(edit);
        });
        true
    }

    fn reload(&mut self, layer: usize) {
        self.played[layer] = self.banks[layer].clone();
        self.reloaded.push(layer);
    }

    fn playback(&self, layer: usize) -> SequencerPlaybackStatus {
        self.playback[layer]
    }

    fn record(&mut self, layer: usize, recording: bool) {
        self.recorded.push((layer, recording));
    }

    fn run(&mut self, layer: usize, running: bool) {
        self.run.push((layer, running));
    }

    fn tempo(&self, _layer: usize) -> Tempo {
        Tempo {
            bpm: 120.0,
            follows_clock: false,
        }
    }

    fn set_bpm(&mut self, _layer: usize, _bpm: f32) {}

    fn drums(&self) -> Vec<Drum> {
        self.drums.clone()
    }

    // No arpeggiator, so the defaults for its division stay.

    fn unnamed_pattern(&self, pattern: &Pattern) -> &'static str {
        if pattern.rows.is_empty() {
            "Empty"
        } else {
            "Pattern"
        }
    }

    fn destinations(&self) -> impl Iterator<Item = ModDestinationIndex> {
        [CUTOFF, PITCH, PAN].into_iter()
    }

    fn destination(&self, index: ModDestinationIndex) -> Option<Destination> {
        let (name, semitones) = match index {
            CUTOFF => ("Cutoff", None),
            PITCH => ("Pitch", Some(PITCH_SEMITONES)),
            PAN => ("Pan", None),
            _ => return None,
        };
        Some(Destination {
            name: name.into(),
            semitones,
        })
    }

    fn glide_seconds(&self, time: f32) -> f32 {
        time * 10.0
    }
}
