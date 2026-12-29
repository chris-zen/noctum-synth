//! Hesper's sequencer: what the sequencer views ask of it, and its Sequencer
//! tab, which has the layer bar above them.

use eframe::egui;

use noctum_core::{
    ClockDivision,
    control::ModDestinationIndex,
    midi::clock::MidiClockMode,
    sequencer::{BankEdit, Pattern, PatternBank},
};
use noctum_desktop_core::sequencer::{
    Destination, Notice, PatternView, SequencerHost, SequencerPlaybackStatus, Tempo, sequencer_tab,
};
use noctum_hesper::instrument::{
    LayerId, LayerParam, LayerPlaybackStatus, ModDestination, ParamId, Program, SequencerType,
    sequencer::convert::{kind_of, rev2_sequence},
    units::{SEQUENCED_PITCH_SEMITONES, pattern_glide_seconds},
};

use crate::{
    engine::SynthControl,
    ui::params::{layer_control_bar, layer_index},
};

/// In the order of [`layer_index`].
const LAYERS: [LayerId; 2] = [LayerId::A, LayerId::B];

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    patch: &mut Program,
    edit_layer: &mut LayerId,
    engine: &SynthControl,
    layer_playback: LayerPlaybackStatus,
    playback: [SequencerPlaybackStatus; 2],
    muted: bool,
) {
    layer_control_bar(ui, patch, edit_layer, layer_playback, engine);
    ui.add_space(8.0);
    let layer = layer_index(*edit_layer);
    let mut host = HesperSequencer::new(patch, engine, playback).muted(muted);
    sequencer_tab(ui, view, &mut host, layer);
}

/// The patterns of the live program, and the engine and MIDI output that play
/// them.
pub struct HesperSequencer<'a> {
    patch: &'a mut Program,
    engine: &'a SynthControl,
    playback: [SequencerPlaybackStatus; 2],
    muted: bool,
}

impl<'a> HesperSequencer<'a> {
    pub fn new(
        patch: &'a mut Program,
        engine: &'a SynthControl,
        playback: [SequencerPlaybackStatus; 2],
    ) -> Self {
        Self {
            patch,
            engine,
            playback,
            muted: false,
        }
    }

    /// Whether the app silences the synth, so that a program sent again stays
    /// silent.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
}

impl SequencerHost for HesperSequencer<'_> {
    fn layer_names(&self) -> &'static [&'static str] {
        &["A", "B"]
    }

    fn bank(&self, layer: usize) -> &PatternBank {
        self.patch.patterns.layer(LAYERS[layer])
    }

    fn bank_mut(&mut self, layer: usize) -> &mut PatternBank {
        self.patch.patterns.layer_mut(LAYERS[layer])
    }

    fn send_edit(&mut self, layer: usize, edit: BankEdit) {
        self.engine.edit_pattern(LAYERS[layer], edit);
    }

    fn send_change(&mut self, layer: usize, before: &PatternBank) -> bool {
        let layer = LAYERS[layer];
        let now = self.patch.patterns.layer(layer);
        self.engine.change_patterns(layer, before, now)
    }

    fn reload(&mut self, layer: usize) {
        self.engine
            .reload_program_preserving_edit(self.patch, LAYERS[layer], self.muted);
    }

    fn playback(&self, layer: usize) -> SequencerPlaybackStatus {
        self.playback[layer]
    }

    fn record(&mut self, layer: usize, recording: bool) {
        self.engine.record_pattern(LAYERS[layer], recording);
    }

    fn run(&mut self, layer: usize, running: bool) {
        self.engine
            .set_patch_sequencers_running(self.patch.mode, LAYERS[layer], running);
    }

    fn tempo(&self, layer: usize) -> Tempo {
        let clock = self.engine.clock_status_for_ui().filter(|status| {
            matches!(
                status.configured_mode,
                MidiClockMode::Slave | MidiClockMode::SlaveNoStartStop
            )
        });
        Tempo {
            bpm: clock.map_or(self.patch.layer(LAYERS[layer]).bpm, |status| {
                status.effective_bpm
            }),
            follows_clock: clock.is_some(),
        }
    }

    fn arp_takes_keys(&self, layer: usize) -> bool {
        self.patch.layer(LAYERS[layer]).arp.enabled
    }

    fn set_bpm(&mut self, layer: usize, bpm: f32) {
        let param = ParamId::Layer(LayerParam::Bpm);
        self.patch.layer_mut(LAYERS[layer]).set_param(param, bpm);
        self.engine.set_param(param, bpm);
    }

    fn arp_division(&self, layer: usize) -> Option<ClockDivision> {
        Some(self.patch.layer(LAYERS[layer]).clock_divide)
    }

    fn set_arp_division(&mut self, layer: usize, division: ClockDivision) {
        let param = ParamId::Layer(LayerParam::ClockDivide);
        let value = division.index() as f32;
        self.patch.layer_mut(LAYERS[layer]).set_param(param, value);
        self.engine.set_param(param, value);
    }

    /// Which of Hesper's two sequencers the pattern is like.
    fn unnamed_pattern(&self, pattern: &Pattern) -> &'static str {
        match kind_of(pattern) {
            Some(SequencerType::Gated) => "Gated",
            Some(SequencerType::Polyphonic) => "Polyphonic",
            None => "Empty",
        }
    }

    fn destinations(&self) -> impl Iterator<Item = ModDestinationIndex> {
        ModDestination::ALL
            .into_iter()
            .filter(|&destination| destination != ModDestination::Off)
            .map(ModDestinationIndex::from)
    }

    fn destination(&self, index: ModDestinationIndex) -> Option<Destination> {
        let destination = ModDestination::try_from(index).ok()?;
        let pitch = destination.is_oscillator_pitch();
        Some(Destination {
            name: destination.name().into(),
            semitones: pitch.then_some(SEQUENCED_PITCH_SEMITONES),
        })
    }

    fn glide_seconds(&self, time: f32) -> f32 {
        pattern_glide_seconds(time)
    }

    /// The hardware takes only patterns that its own sequencers can play.
    fn notice(&self, layer: usize) -> Option<Notice> {
        if !self.engine.midi_output_connected() {
            return None;
        }
        let division = self.patch.layer(LAYERS[layer]).clock_divide;
        let (_, misfit) = rev2_sequence(self.patch.patterns.layer(LAYERS[layer]), division);
        misfit.map(|misfit| Notice {
            text: "Pattern not sent to MIDI",
            explanation: format!("A Prophet Rev2 cannot play it exactly: {}", misfit.reason()),
        })
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::{
        BankEdit, ParamSettings, PatternEdit, PatternName, RowKind, RowSettings,
    };
    use noctum_desktop_core::sequencer::{PatternKey, PatternView, SequencerHost};
    use noctum_hesper::instrument::ControlMessage;

    use crate::engine::{AudioCommand, SynthAudio, create_synth_engine_bridge};

    use super::*;

    #[test]
    fn edits_of_the_editor_reach_the_patch_and_the_engine_on_their_layer() {
        let (mut audio, bridge) = create_synth_engine_bridge(1);
        let mut patch = Program::default();
        patch.patterns.layer_b.apply(with_row(0));
        let mut played = patch.patterns.clone();
        let mut view = PatternView::default();
        let mut host = HesperSequencer::new(&mut patch, &bridge.control, Default::default());
        for key in [PatternKey::Toggle, PatternKey::Change(1), PatternKey::Mute] {
            view.handle_key(key, &mut host, 1);
        }
        let row = &patch.patterns.layer_b.selected().rows[0];
        assert!(row.note_steps()[0].on && row.settings.muted);
        drain(&mut audio, &mut played);
        assert_eq!(played, patch.patterns);
    }

    #[test]
    fn a_pasted_pattern_reaches_the_engine_as_edits() {
        let (mut audio, bridge) = create_synth_engine_bridge(1);
        let mut patch = Program::default();
        patch.patterns.layer_a.apply(with_row(0));
        let mut played = patch.patterns.clone();
        let mut host = HesperSequencer::new(&mut patch, &bridge.control, Default::default());
        let before = host.bank(0).clone();
        let mut pasted = before.selected().clone();
        pasted.name = PatternName::new("Bass");
        let bank = host.bank_mut(0);
        bank.apply(BankEdit::Insert { pattern: 1 });
        *bank.get_mut(1).unwrap() = pasted;
        bank.apply(BankEdit::Select {
            pattern: 1,
            now: false,
        });
        assert!(host.send_change(0, &before));
        drain(&mut audio, &mut played);
        assert_eq!(played, patch.patterns);
    }

    #[test]
    fn patterns_without_a_name_have_that_of_the_sequencer_they_are_like() {
        let (_audio, bridge) = create_synth_engine_bridge(1);
        let mut patch = Program::default();
        let host = HesperSequencer::new(&mut patch, &bridge.control, Default::default());
        let mut pattern = Pattern::default();
        assert_eq!(host.unnamed_pattern(&pattern), "Empty");
        pattern.apply(PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings {
                kind: RowKind::Param(ParamSettings::default()),
                ..RowSettings::default()
            },
        });
        assert_eq!(host.unnamed_pattern(&pattern), "Gated");
        pattern.apply(PatternEdit::InsertRow {
            row: 1,
            settings: RowSettings::for_note(36),
        });
        assert_eq!(host.unnamed_pattern(&pattern), "Polyphonic");
    }

    #[test]
    fn a_parameter_row_moves_every_destination_and_only_pitches_count_semitones() {
        let (_audio, bridge) = create_synth_engine_bridge(1);
        let mut patch = Program::default();
        let host = HesperSequencer::new(&mut patch, &bridge.control, Default::default());
        let offered: Vec<_> = host.destinations().collect();
        assert_eq!(offered.len(), ModDestination::ALL.len() - 1);
        let pitches: Vec<_> = offered
            .into_iter()
            .filter_map(|index| host.destination(index))
            .filter(|destination| destination.semitones.is_some())
            .map(|destination| destination.name)
            .collect();
        assert_eq!(pitches, ["Osc 1 Freq", "Osc 2 Freq", "Osc All Freq"]);
    }

    fn with_row(pattern: u8) -> BankEdit {
        let edit = PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::for_note(36),
        };
        BankEdit::Pattern { pattern, edit }
    }

    /// Applies to `played` the pattern edits that reached the engine.
    fn drain(audio: &mut SynthAudio, played: &mut noctum_hesper::instrument::ProgramPatterns) {
        audio.control.drain(|command| {
            if let AudioCommand::Control(ControlMessage::EditPattern { target, edit }) = command {
                let layer = LayerId::from_target(target, LayerId::A).unwrap();
                played.layer_mut(layer).apply(edit);
            }
        });
    }
}
