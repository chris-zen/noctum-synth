//! The Rev2's sequencer: what the sequencer views ask of it, and its Sequencer
//! tab, which has the layer bar above them.

use eframe::egui;

use synth_core::{
    ClockDivision,
    control::ModDestinationIndex,
    midi::clock::MidiClockMode,
    sequencer::{BankEdit, Pattern, PatternBank},
};
use synth_desktop_core::sequencer::{
    Destination, Notice, SequencerHost, SequencerPlaybackStatus, Tempo,
};
use synth_prophet::rev2::{
    LayerId, LayerParam, LayerPlaybackStatus, ModDestination, ParamId, Program, SequencerType,
    sequencer::convert::{kind_of, rev2_sequence},
    units::{SEQUENCED_PITCH_SEMITONES, pattern_glide_seconds},
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::{layer_control_bar, layer_index},
        pattern_view::PatternView,
        sequencer_view::sequencer_control_bar,
    },
};

/// In the order of [`layer_index`].
const LAYERS: [LayerId; 2] = [LayerId::A, LayerId::B];

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    patch: &mut Program,
    edit_layer: &mut LayerId,
    engine: &SynthEngineControl,
    layer_playback: LayerPlaybackStatus,
    playback: [SequencerPlaybackStatus; 2],
    muted: bool,
) {
    layer_control_bar(ui, patch, edit_layer, layer_playback, engine);
    ui.add_space(8.0);
    let layer = layer_index(*edit_layer);
    let mut host = Rev2Sequencer::new(patch, engine, playback).muted(muted);
    sequencer_control_bar(ui, view, &mut host, layer);
    ui.add_space(8.0);
    view.show(ui, &mut host, layer);
}

/// The patterns of the live program, and the engine and MIDI output that play
/// them.
pub struct Rev2Sequencer<'a> {
    patch: &'a mut Program,
    engine: &'a SynthEngineControl,
    playback: [SequencerPlaybackStatus; 2],
    muted: bool,
}

impl<'a> Rev2Sequencer<'a> {
    pub fn new(
        patch: &'a mut Program,
        engine: &'a SynthEngineControl,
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

impl SequencerHost for Rev2Sequencer<'_> {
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

    /// Which of the Rev2's two sequencers the pattern is like.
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
            name: destination.name(),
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
