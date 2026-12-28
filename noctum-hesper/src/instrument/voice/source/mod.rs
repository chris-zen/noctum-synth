//! Source engines: everything that produces a voice block's signal before
//! the filter.
//!
//! Three layers are involved:
//!
//! 1. `noctum_core::dsp::oscillator`: one oscillator, vectorised over the lanes of
//!    a block.
//! 2. An engine, such as [`HesperEngine`]: the oscillators, sub oscillator,
//!    noise, mix and sync of one synthesizer architecture. Every engine
//!    implements [`SourceEngine`] and defines its own parameters.
//! 3. [`SourceEngineSlot`] (this module): the one engine a voice block is
//!    using, out of those compiled into the build.
//!
//! Parameters, notes, control updates and rendering all go to the engine in
//! the slot. Selecting another kind is requested first and takes effect on
//! the next control tick: the new engine is built there and takes over the
//! settings and note pitch of the one it replaces.
//!
//! To add an engine: implement [`SourceEngine`], add a variant to
//! [`SourceEngineKind`] and to the slot's engine enum, and add its cargo
//! feature.

pub(crate) mod hesper;
#[cfg(feature = "engine-analog-fast")]
pub(crate) mod hesper_fast;

use noctum_core::{
    dsp::{
        BandlimitingMethod, DEFAULT_BANDLIMITING_METHOD, MeasuredBankId, MeasuredSupportStatus,
        Waveform,
    },
    profiling::RenderContext,
    voice::VoicesVecF32,
};
use noctum_placement::{audio_rate, control_rate};

use crate::instrument::{ParamId, patch::LayerPatch};

use super::keyboard_pitch::KeyboardSemitones;

pub use hesper::{HesperEngine, HesperParam, OscillatorModulation, OscillatorParams, SourceOutput};

/// A parameter of the source engine.
///
/// Each engine architecture defines its own parameters, so there is one
/// variant per architecture. The analog and measured Rev2 engines share
/// [`HesperParam`] because they have the same controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceParam {
    Hesper(HesperParam),
}

/// What a voice needs from the engine that produces its source signal.
///
/// An engine owns its parameters: [`Self::ParamId`] names them and
/// [`Self::param`] says which patch-wide addresses reach it. Settings that are
/// not parameters, such as the band-limiting method or the measured bank,
/// stay on the engine that has them.
pub trait SourceEngine {
    /// The engine's own parameters.
    type ParamId: Copy;

    /// The engine's parameter behind a patch-wide address, or `None` when the
    /// address belongs to something else.
    fn param(id: ParamId) -> Option<Self::ParamId>;

    /// Takes every setting of the engine from a patch.
    fn apply_params(&mut self, patch: &LayerPatch);

    /// Requests a parameter value, heard from the next control update.
    /// Returns whether the engine uses the parameter.
    fn set_param(&mut self, param: Self::ParamId, value: f32) -> bool;

    /// Sets the pitch of every lane without starting a note.
    fn set_note_frequency(&mut self, frequency: VoicesVecF32);

    /// Starts a note on `lane` at the pitch `frequency` holds for it.
    fn note_on(&mut self, lane: usize, frequency: VoicesVecF32);

    /// Starts a note on `lane` at the keyboard pitch, which may be gliding.
    fn trigger_note(&mut self, lane: usize, keyboard: KeyboardSemitones);

    /// Sets the keyboard pitch of every lane without starting a note.
    fn set_keyboard_pitch(&mut self, keyboard: KeyboardSemitones);

    /// Applies requested settings, keyboard pitch and modulation; called
    /// once per control tick.
    fn update_control(
        &mut self,
        keyboard: Option<KeyboardSemitones>,
        modulation: &OscillatorModulation,
        context: &mut RenderContext<'_>,
    );

    /// Renders one sample from the last applied control state.
    fn render_audio(&mut self, context: &mut RenderContext<'_>) -> SourceOutput;
}

/// One of the two main oscillators of an oscillator-based engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OscSlot {
    Osc1,
    Osc2,
}

impl OscSlot {
    pub const ALL: [Self; 2] = [Self::Osc1, Self::Osc2];

    /// Zero-based position, for arrays that hold one value per oscillator.
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The parameters one oscillator has. Oscillator-based engines embed this in
/// their own parameter enum, as [`HesperParam::Osc`] does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OscParam {
    Waveform,
    Enabled,
    /// Coarse pitch in semitones.
    Pitch,
    FineTune,
    /// Pulse width or wave shape.
    Shape,
    Level,
    /// Restart the wave at every note.
    NoteReset,
    /// Follow the keyboard, or stay at a fixed pitch.
    KeyTrack,
    Glide,
}

/// The Rev2 architecture with analog (band-limited) oscillators.
#[cfg(feature = "engine-analog")]
pub type AnalogEngine = HesperEngine;

/// The Rev2 architecture with measured oscillators.
/// The cost-reduced copy of the analog Rev2 engine.
#[cfg(feature = "engine-analog-fast")]
pub type AnalogFastEngine = hesper_fast::HesperFastEngine;

#[cfg(feature = "engine-measured")]
pub type MeasuredEngine = HesperEngine<
    noctum_core::dsp::MeasuredOscillator<{ noctum_core::voice::block_layout::BLOCK_REGISTERS }>,
>;

/// Stable, session-level source engine selection.
///
/// A kind names how the sound is made and whose architecture it follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceEngineKind {
    #[cfg(feature = "engine-analog")]
    Analog,
    #[cfg(feature = "engine-measured")]
    Measured,
    #[cfg(feature = "engine-analog-fast")]
    AnalogFast,
}

impl SourceEngineKind {
    pub const ALL: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "engine-analog")]
        ("analog", Self::Analog),
        #[cfg(feature = "engine-measured")]
        ("measured", Self::Measured),
        #[cfg(feature = "engine-analog-fast")]
        ("analog-fast", Self::AnalogFast),
    ];

    /// Ids written by earlier versions; read by [`Self::from_id`], never written.
    const LEGACY_IDS: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "engine-analog")]
        ("blep", Self::Analog),
        #[cfg(feature = "engine-analog")]
        ("analog-rev2", Self::Analog),
        #[cfg(feature = "engine-measured")]
        ("wavetable", Self::Measured),
        #[cfg(feature = "engine-measured")]
        ("measured-rev2", Self::Measured),
    ];

    pub const fn id(self) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => "analog",
            #[cfg(feature = "engine-measured")]
            Self::Measured => "measured",
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => "analog-fast",
        }
    }

    /// Resolves a saved id, including the ids earlier versions wrote.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .chain(Self::LEGACY_IDS)
            .find_map(|&(candidate_id, engine)| (candidate_id == id).then_some(engine))
    }

    pub const fn name(self) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => "Analog",
            #[cfg(feature = "engine-measured")]
            Self::Measured => "Measured",
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => "Analog Fast",
        }
    }

    /// Kinds there are, with or without this build's.
    pub(crate) const KIND_COUNT: usize = Self::KIND_NAMES.len();
    const KIND_NAMES: [&'static str; 3] = ["Analog", "Measured", "Analog Fast"];

    /// The kind's number, which is the same in every build.
    pub(crate) const fn index(self) -> usize {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => 0,
            #[cfg(feature = "engine-measured")]
            Self::Measured => 1,
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => 2,
        }
    }

    pub(crate) fn from_index(index: usize) -> Option<Self> {
        Self::ALL
            .iter()
            .map(|&(_, engine)| engine)
            .find(|engine| engine.index() == index)
    }

    pub(crate) fn name_of_index(index: usize) -> &'static str {
        Self::KIND_NAMES[index]
    }

    pub const fn default_engine() -> Self {
        #[cfg(feature = "engine-analog")]
        return Self::Analog;
        #[cfg(all(not(feature = "engine-analog"), feature = "engine-analog-fast"))]
        return Self::AnalogFast;
        #[cfg(all(
            not(feature = "engine-analog"),
            not(feature = "engine-analog-fast"),
            feature = "engine-measured"
        ))]
        Self::Measured
    }

    pub const fn blep_methods(self) -> &'static [BandlimitingMethod] {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => BandlimitingMethod::ALL,
            #[cfg(feature = "engine-measured")]
            Self::Measured => &[],
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => BandlimitingMethod::ALL,
        }
    }

    pub const fn measured_banks(self) -> &'static [(&'static str, MeasuredBankId)] {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => &[],
            #[cfg(feature = "engine-measured")]
            Self::Measured => MeasuredBankId::ALL,
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => &[],
        }
    }

    /// The engine together with the variant it is set to, as shown in a list.
    pub const fn selection_name(
        self,
        _blep_method: BandlimitingMethod,
        _bank: MeasuredBankId,
    ) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => match _blep_method {
                BandlimitingMethod::Blep => "Analog Rev2 (Table BLEP)",
                BandlimitingMethod::PolyBlep => "Analog Rev2 (PolyBLEP / PolyBLAMP)",
            },
            #[cfg(feature = "engine-measured")]
            Self::Measured => match _bank {
                MeasuredBankId::Monologue => "Measured Rev2 (Monologue)",
                MeasuredBankId::Prophet5 => "Measured Rev2 (Prophet-5 V)",
            },
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => match _blep_method {
                BandlimitingMethod::Blep => "Analog Fast (Table BLEP)",
                BandlimitingMethod::PolyBlep => "Analog Fast (PolyBLEP / PolyBLAMP)",
            },
        }
    }
}

/// The source engine of one voice block.
///
/// The slot holds one engine at a time. Selecting another kind builds that
/// engine on the next control tick and hands it the settings and the pitch of
/// the one it replaces, so held notes continue at their pitch; the phase and
/// history of the replaced engine are not kept.
pub struct SourceEngineSlot {
    engine: Engine,
    requested: SourceEngineKind,
    sample_rate: f32,
    block_index: usize,
    #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
    blep_method: BandlimitingMethod,
    #[cfg(feature = "engine-measured")]
    measured_bank: MeasuredBankId,
}

/// The engines a slot can hold: one variant per engine compiled into the
/// build.
///
/// The engine is stored in place, so the slot is as large as the largest
/// engine and replacing one never allocates.
#[allow(clippy::large_enum_variant)]
enum Engine {
    #[cfg(feature = "engine-analog")]
    Analog(AnalogEngine),
    #[cfg(feature = "engine-measured")]
    Measured(MeasuredEngine),
    #[cfg(feature = "engine-analog-fast")]
    AnalogFast(AnalogFastEngine),
}

/// Runs `$body` on the engine in the slot, whichever kind it is.
macro_rules! with_engine {
    ($slot_engine:expr, $engine:ident => $body:expr) => {
        match $slot_engine {
            #[cfg(feature = "engine-analog")]
            Engine::Analog($engine) => $body,
            #[cfg(feature = "engine-measured")]
            Engine::Measured($engine) => $body,
            #[cfg(feature = "engine-analog-fast")]
            Engine::AnalogFast($engine) => $body,
        }
    };
}

impl SourceEngineSlot {
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    pub fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        let kind = SourceEngineKind::default_engine();
        #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
        let blep_method = DEFAULT_BANDLIMITING_METHOD;
        #[cfg(feature = "engine-measured")]
        let measured_bank = MeasuredBankId::Monologue;
        Self {
            engine: Engine::build(
                kind,
                sample_rate,
                block_index,
                #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
                blep_method,
                #[cfg(feature = "engine-measured")]
                measured_bank,
            ),
            requested: kind,
            sample_rate,
            block_index,
            #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
            blep_method,
            #[cfg(feature = "engine-measured")]
            measured_bank,
        }
    }

    /// Requested engine selection; becomes audible at the next control update.
    pub const fn requested(&self) -> SourceEngineKind {
        self.requested
    }

    pub fn select(&mut self, next: SourceEngineKind) {
        self.requested = next;
    }

    /// Selects `next` and builds it at once instead of on the next control
    /// tick. For offline renders that compare engines from a clean start.
    pub fn select_now(&mut self, next: SourceEngineKind) {
        self.requested = next;
        self.apply_selection();
    }

    pub const fn blep_method(&self) -> BandlimitingMethod {
        #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
        return self.blep_method;
        #[cfg(not(any(feature = "engine-analog", feature = "engine-analog-fast")))]
        DEFAULT_BANDLIMITING_METHOD
    }

    /// Sets the band-limiting method of the analog engine. It is remembered
    /// while another engine is in the slot.
    pub fn set_blep_method(&mut self, method: BandlimitingMethod) {
        #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
        if self.blep_method != method {
            self.blep_method = method;
            match &mut self.engine {
                #[cfg(feature = "engine-analog")]
                Engine::Analog(engine) => engine.set_bandlimiting_method(method),
                #[cfg(feature = "engine-analog-fast")]
                Engine::AnalogFast(engine) => engine.set_bandlimiting_method(method),
                #[allow(unreachable_patterns)]
                _ => {}
            }
        }
        #[cfg(not(any(feature = "engine-analog", feature = "engine-analog-fast")))]
        let _ = method;
    }

    pub const fn measured_bank(&self) -> MeasuredBankId {
        #[cfg(feature = "engine-measured")]
        return self.measured_bank;
        #[cfg(not(feature = "engine-measured"))]
        MeasuredBankId::Monologue
    }

    /// Sets the bank of the measured engine. It is remembered while another
    /// engine is in the slot.
    pub fn set_measured_bank(&mut self, bank: MeasuredBankId) {
        #[cfg(feature = "engine-measured")]
        if self.measured_bank != bank {
            self.measured_bank = bank;
            #[allow(irrefutable_let_patterns)]
            if let Engine::Measured(engine) = &mut self.engine {
                engine.set_measured_bank(bank.compiled_bank());
            }
        }
        #[cfg(not(feature = "engine-measured"))]
        let _ = bank;
    }

    pub fn measured_support_status(&self) -> MeasuredSupportStatus {
        match &self.engine {
            #[cfg(feature = "engine-analog")]
            Engine::Analog(_) => MeasuredSupportStatus::Measured,
            #[cfg(feature = "engine-measured")]
            Engine::Measured(engine) => engine.measured_support_status(),
            #[cfg(feature = "engine-analog-fast")]
            Engine::AnalogFast(_) => MeasuredSupportStatus::Measured,
        }
    }

    #[cfg(test)]
    pub(crate) fn params(&self) -> &hesper::RequestedParams {
        with_engine!(&self.engine, engine => engine.params())
    }

    pub fn osc1_frequency_hz(&self) -> VoicesVecF32 {
        with_engine!(&self.engine, engine => engine.osc1_frequency_hz())
    }

    pub fn apply_params(&mut self, patch: &LayerPatch) {
        with_engine!(&mut self.engine, engine => engine.apply_params(patch));
    }

    /// Routes a parameter to the engine in the slot. Returns whether the
    /// engine uses it.
    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        with_engine!(&mut self.engine, engine => set_engine_param(engine, id, value))
    }

    /// Applies keyboard pitch changes, pitch modulation, and shape modulation; call once per control tick.
    #[control_rate]
    pub fn update_control(
        &mut self,
        keyboard: Option<KeyboardSemitones>,
        modulation: &OscillatorModulation,
        context: &mut RenderContext<'_>,
    ) {
        self.apply_selection();
        with_engine!(&mut self.engine, engine => engine.update_control(keyboard, modulation, context));
    }

    /// Renders one audio sample from the last applied control state.
    #[audio_rate]
    pub fn render_audio(&mut self, context: &mut RenderContext<'_>) -> SourceOutput {
        with_engine!(&mut self.engine, engine => engine.render_audio(context))
    }

    pub fn set_note_frequency(&mut self, frequency: VoicesVecF32) {
        with_engine!(&mut self.engine, engine => engine.set_note_frequency(frequency));
    }

    pub fn note_on(&mut self, lane: usize, frequency: VoicesVecF32) {
        with_engine!(&mut self.engine, engine => engine.note_on(lane, frequency));
    }

    pub(crate) fn trigger_note(&mut self, lane: usize, keyboard: KeyboardSemitones) {
        with_engine!(&mut self.engine, engine => engine.trigger_note(lane, keyboard));
    }

    pub(crate) fn set_keyboard_pitch(&mut self, keyboard: KeyboardSemitones) {
        with_engine!(&mut self.engine, engine => engine.set_keyboard_pitch(keyboard));
    }

    /// Replaces the engine in the slot when another kind was requested.
    fn apply_selection(&mut self) {
        if self.requested == self.engine.kind() {
            return;
        }
        let mut next = Engine::build(
            self.requested,
            self.sample_rate,
            self.block_index,
            #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
            self.blep_method,
            #[cfg(feature = "engine-measured")]
            self.measured_bank,
        );
        next.continue_from(&self.engine);
        self.engine = next;
    }
}

impl Engine {
    fn build(
        kind: SourceEngineKind,
        sample_rate: f32,
        block_index: usize,
        #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
        blep_method: BandlimitingMethod,
        #[cfg(feature = "engine-measured")] measured_bank: MeasuredBankId,
    ) -> Self {
        match kind {
            #[cfg(feature = "engine-analog")]
            SourceEngineKind::Analog => {
                let mut engine = AnalogEngine::new_seeded(sample_rate, block_index);
                engine.set_bandlimiting_method(blep_method);
                Self::Analog(engine)
            }
            #[cfg(feature = "engine-measured")]
            SourceEngineKind::Measured => Self::Measured(MeasuredEngine::new_measured_seeded(
                sample_rate,
                measured_bank.compiled_bank(),
                block_index,
            )),
            #[cfg(feature = "engine-analog-fast")]
            SourceEngineKind::AnalogFast => {
                let mut engine = AnalogFastEngine::new_seeded(sample_rate, block_index);
                engine.set_bandlimiting_method(blep_method);
                Self::AnalogFast(engine)
            }
        }
    }

    const fn kind(&self) -> SourceEngineKind {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog(_) => SourceEngineKind::Analog,
            #[cfg(feature = "engine-measured")]
            Self::Measured(_) => SourceEngineKind::Measured,
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast(_) => SourceEngineKind::AnalogFast,
        }
    }

    /// Takes over from the engine this one replaces. Engines of the same
    /// architecture hand over their settings and pitch directly.
    fn continue_from(&mut self, previous: &Self) {
        #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
        match (&mut *self, previous) {
            (Self::Analog(next), Self::Measured(previous)) => next.continue_from(previous),
            (Self::Measured(next), Self::Analog(previous)) => next.continue_from(previous),
            _ => {}
        }
        #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
        match (&mut *self, previous) {
            (Self::AnalogFast(next), Self::Analog(previous)) => next.continue_from(previous),
            (Self::Analog(next), Self::AnalogFast(previous)) => next.continue_from_fast(previous),
            _ => {}
        }
        #[cfg(not(any(
            all(feature = "engine-analog", feature = "engine-measured"),
            all(feature = "engine-analog", feature = "engine-analog-fast")
        )))]
        let _ = previous;
    }
}

fn set_engine_param<Engine: SourceEngine>(engine: &mut Engine, id: ParamId, value: f32) -> bool {
    Engine::param(id).is_some_and(|param| engine.set_param(param, value))
}

/// Isolated single-oscillator renderer used by desktop analysis views.
/// Selection and DSP both go through the same slot as live audio.
pub struct OscillatorPreview {
    slot: SourceEngineSlot,
    frequency_hz: f32,
}

impl OscillatorPreview {
    pub fn new(
        sample_rate: f32,
        engine: SourceEngineKind,
        blep_method: BandlimitingMethod,
        bank: MeasuredBankId,
    ) -> Self {
        let mut slot = SourceEngineSlot::new(sample_rate);
        slot.set_blep_method(blep_method);
        slot.set_measured_bank(bank);
        slot.select(engine);
        for (id, value) in [
            (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 1.0),
            (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0),
            (ParamId::hesper(HesperParam::Mix), 0.0),
            (ParamId::hesper(HesperParam::SubLevel), 0.0),
            (ParamId::hesper(HesperParam::NoiseLevel), 0.0),
            (ParamId::hesper(HesperParam::Slop), 0.0),
            (ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset), 1.0),
            (ParamId::hesper_osc(OscSlot::Osc1, OscParam::KeyTrack), 1.0),
        ] {
            slot.set_param(id, value);
        }
        Self {
            slot,
            frequency_hz: 440.0,
        }
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.slot.set_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
            waveform.index() as f32,
        );
    }

    pub fn set_shape(&mut self, shape: f32) {
        self.slot
            .set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), shape);
    }

    pub fn set_frequency(&mut self, frequency_hz: f32) {
        self.frequency_hz = frequency_hz.max(0.0);
        self.slot
            .set_note_frequency(VoicesVecF32::splat(self.frequency_hz));
    }

    pub fn reset(&mut self) {
        self.slot.note_on(0, VoicesVecF32::splat(self.frequency_hz));
    }

    pub fn next_sample(&mut self, context: &mut RenderContext<'_>) -> f32 {
        self.slot
            .update_control(None, &OscillatorModulation::default(), context);
        self.slot.render_audio(context).audio.lane(0)
    }

    pub fn measured_support_status(&self) -> MeasuredSupportStatus {
        self.slot.measured_support_status()
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "engine-measured")]
    use super::{MeasuredBankId, OscillatorPreview};
    use super::{SourceEngineKind, SourceEngineSlot};
    #[cfg(feature = "engine-analog")]
    use crate::instrument::voice::source::{HesperEngine, SourceEngine};
    use noctum_core::{
        dsp::Waveform,
        voice::block_layout::{VOICES_PER_BLOCK, VoicesVecF32},
    };

    use crate::instrument::{
        HesperParam, OscParam, OscSlot, ParamId, voice::source::OscillatorModulation,
    };

    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    #[test]
    fn engine_selection_is_applied_only_on_a_control_tick() {
        let mut slot = SourceEngineSlot::new(48_000.0);
        let mut reference = SourceEngineSlot::new(48_000.0);
        let mut context = noctum_core::create_render_context!();
        for engine in [&mut slot, &mut reference] {
            engine.set_note_frequency(VoicesVecF32::splat(220.0));
            engine.update_control(None, &OscillatorModulation::default(), &mut context);
        }
        slot.select(SourceEngineKind::Measured);
        assert_eq!(slot.requested(), SourceEngineKind::Measured);
        for _ in 0..32 {
            assert_eq!(
                slot.render_audio(&mut context).audio,
                reference.render_audio(&mut context).audio
            );
        }
        assert_eq!(slot.engine.kind(), SourceEngineKind::Analog);
        slot.update_control(None, &OscillatorModulation::default(), &mut context);
        assert_eq!(slot.engine.kind(), SourceEngineKind::Measured);
        assert_eq!(slot.osc1_frequency_hz(), reference.osc1_frequency_hz());
    }

    #[test]
    #[cfg(feature = "engine-analog")]
    fn the_slot_renders_the_same_as_the_engine_it_holds() {
        let mut reference = HesperEngine::new(48_000.0);
        let mut slot = SourceEngineSlot::new(48_000.0);
        reference.set_param(
            HesperParam::Osc(OscSlot::Osc1, OscParam::Waveform),
            Waveform::Saw.index() as f32,
        );
        reference.set_param(
            HesperParam::Osc(OscSlot::Osc2, OscParam::Waveform),
            Waveform::Pulse.index() as f32,
        );
        reference.set_param(HesperParam::Osc(OscSlot::Osc1, OscParam::Shape), 0.23);
        reference.set_param(HesperParam::Osc(OscSlot::Osc2, OscParam::Shape), 0.67);
        reference.set_param(HesperParam::Mix, 0.41);
        reference.set_param(HesperParam::SubLevel, 0.2);
        reference.set_note_frequency(VoicesVecF32::splat(220.0));
        slot.set_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
            Waveform::Saw.index() as f32,
        );
        slot.set_param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
            Waveform::Pulse.index() as f32,
        );
        slot.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.23);
        slot.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape), 0.67);
        slot.set_param(ParamId::hesper(HesperParam::Mix), 0.41);
        slot.set_param(ParamId::hesper(HesperParam::SubLevel), 0.2);
        slot.set_note_frequency(VoicesVecF32::splat(220.0));

        for _ in 0..512 {
            let mut reference_context = noctum_core::create_render_context!();
            let mut owner_context = noctum_core::create_render_context!();
            let reference = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let owned = {
                slot.update_control(None, &OscillatorModulation::default(), &mut owner_context);
                slot.render_audio(&mut owner_context)
            };
            assert_eq!(
                reference
                    .audio
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                owned
                    .audio
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits)
            );
            assert_eq!(
                reference
                    .osc1
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                owned
                    .osc1
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits)
            );
        }
    }

    #[test]
    #[cfg(feature = "engine-analog")]
    fn changing_blep_method_retains_the_engine_and_phase() {
        let mut reference = HesperEngine::new(48_000.0);
        let mut slot = SourceEngineSlot::new(48_000.0);
        reference.set_note_frequency(VoicesVecF32::splat(220.0));
        slot.set_note_frequency(VoicesVecF32::splat(220.0));
        for _ in 0..127 {
            let mut reference_context = noctum_core::create_render_context!();
            let mut owner_context = noctum_core::create_render_context!();
            let _ = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let _ = {
                slot.update_control(None, &OscillatorModulation::default(), &mut owner_context);
                slot.render_audio(&mut owner_context)
            };
        }

        reference.set_bandlimiting_method(noctum_core::dsp::BandlimitingMethod::PolyBlep);
        slot.set_blep_method(noctum_core::dsp::BandlimitingMethod::PolyBlep);
        assert_eq!(
            slot.blep_method(),
            noctum_core::dsp::BandlimitingMethod::PolyBlep
        );
        for _ in 0..32 {
            let mut reference_context = noctum_core::create_render_context!();
            let mut owner_context = noctum_core::create_render_context!();
            let expected = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let actual = {
                slot.update_control(None, &OscillatorModulation::default(), &mut owner_context);
                slot.render_audio(&mut owner_context)
            };
            assert_eq!(
                expected
                    .audio
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                actual
                    .audio
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                "BLEP method change discarded oscillator history"
            );
        }
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn measured_bank_round_trip_retains_phase_history() {
        fn configured() -> SourceEngineSlot {
            let mut slot = SourceEngineSlot::new(96_000.0);
            slot.select(SourceEngineKind::Measured);
            slot.set_param(
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Pulse.index() as f32,
            );
            slot.set_note_frequency(VoicesVecF32::splat(220.0));
            slot
        }

        let mut reference = configured();
        let mut changed = configured();
        for _ in 0..127 {
            let mut reference_context = noctum_core::create_render_context!();
            let mut changed_context = noctum_core::create_render_context!();
            let _ = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let _ = {
                changed.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut changed_context,
                );
                changed.render_audio(&mut changed_context)
            };
        }
        changed.set_measured_bank(MeasuredBankId::Prophet5);
        changed.set_measured_bank(MeasuredBankId::Monologue);

        for _ in 0..32 {
            let mut reference_context = noctum_core::create_render_context!();
            let mut changed_context = noctum_core::create_render_context!();
            let expected = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let actual = {
                changed.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut changed_context,
                );
                changed.render_audio(&mut changed_context)
            };
            assert_eq!(
                expected
                    .audio
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                actual
                    .audio
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                "bank round trip discarded measured phase history"
            );
        }
    }

    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    #[test]
    fn a_selection_reverted_before_the_control_tick_keeps_the_engine() {
        fn configured() -> SourceEngineSlot {
            let mut slot = SourceEngineSlot::new(48_000.0);
            slot.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch), 24.0);
            slot.trigger_note(0, [[72.0; VOICES_PER_BLOCK]; 2]);
            slot
        }

        let mut reference = configured();
        let mut switched = configured();
        for _ in 0..128 {
            let mut reference_context = noctum_core::create_render_context!();
            let mut switched_context = noctum_core::create_render_context!();
            let _ = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let _ = {
                switched.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut switched_context,
                );
                switched.render_audio(&mut switched_context)
            };
        }

        let pitch_before = switched.osc1_frequency_hz();
        switched.select(SourceEngineKind::Measured);
        assert_eq!(switched.osc1_frequency_hz(), pitch_before);
        switched.select(SourceEngineKind::Analog);

        let mut reference_context = noctum_core::create_render_context!();
        let mut switched_context = noctum_core::create_render_context!();
        let expected = {
            reference.update_control(
                None,
                &OscillatorModulation::default(),
                &mut reference_context,
            );
            reference.render_audio(&mut reference_context)
        };
        let actual = {
            switched.update_control(
                None,
                &OscillatorModulation::default(),
                &mut switched_context,
            );
            switched.render_audio(&mut switched_context)
        };
        assert_eq!(
            expected
                .audio
                .into_array::<VOICES_PER_BLOCK>()
                .map(f32::to_bits),
            actual
                .audio
                .into_array::<VOICES_PER_BLOCK>()
                .map(f32::to_bits),
            "a selection that never reached a control tick replaced the engine"
        );
    }

    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    fn render<const SAMPLES: usize>(
        slot: &mut SourceEngineSlot,
    ) -> [[u32; VOICES_PER_BLOCK]; SAMPLES] {
        core::array::from_fn(|_| {
            let mut context = noctum_core::create_render_context!();
            slot.update_control(None, &OscillatorModulation::default(), &mut context);
            slot.render_audio(&mut context)
                .audio
                .into_array::<VOICES_PER_BLOCK>()
                .map(f32::to_bits)
        })
    }

    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    fn set_test_patch(slot: &mut SourceEngineSlot) {
        for (id, value) in [
            (
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Pulse.index() as f32,
            ),
            (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.31),
            (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0),
            (ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune), 7.0),
            (ParamId::hesper(HesperParam::Mix), 0.4),
            (ParamId::hesper(HesperParam::SubLevel), 0.25),
        ] {
            assert!(slot.set_param(id, value), "{id:?}");
        }
    }

    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    #[test]
    fn a_replacing_engine_takes_over_settings_and_pitch() {
        let mut slot = SourceEngineSlot::new(48_000.0);
        set_test_patch(&mut slot);
        slot.trigger_note(0, [[67.0; VOICES_PER_BLOCK]; 2]);
        render::<64>(&mut slot);
        let settings = slot.params().clone();
        let pitch = slot.osc1_frequency_hz();

        slot.select(SourceEngineKind::Measured);
        render::<1>(&mut slot);

        assert_eq!(slot.engine.kind(), SourceEngineKind::Measured);
        assert_eq!(*slot.params(), settings);
        assert_eq!(slot.osc1_frequency_hz(), pitch);
    }

    /// Returning to an engine builds it again: it sounds like one that was
    /// never replaced, given the same settings and note, and it has the
    /// band-limiting method that was set while it was out of the slot.
    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    #[test]
    fn an_engine_selected_again_starts_fresh_with_its_remembered_settings() {
        let method = noctum_core::dsp::BandlimitingMethod::PolyBlep;
        let note = [[67.0; VOICES_PER_BLOCK]; 2];

        let mut switched = SourceEngineSlot::new(48_000.0);
        set_test_patch(&mut switched);
        switched.trigger_note(0, note);
        render::<64>(&mut switched);
        switched.select(SourceEngineKind::Measured);
        render::<64>(&mut switched);
        switched.set_blep_method(method);
        switched.select(SourceEngineKind::Analog);
        switched.apply_selection();
        assert_eq!(switched.engine.kind(), SourceEngineKind::Analog);
        assert_eq!(switched.blep_method(), method);

        let mut fresh = SourceEngineSlot::new(48_000.0);
        fresh.set_blep_method(method);
        set_test_patch(&mut fresh);

        switched.trigger_note(0, note);
        fresh.trigger_note(0, note);
        assert_eq!(render::<256>(&mut switched), render::<256>(&mut fresh));
    }

    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    #[test]
    fn the_measured_bank_is_remembered_while_another_engine_is_in_the_slot() {
        let mut set_before = SourceEngineSlot::new(48_000.0);
        set_before.set_measured_bank(MeasuredBankId::Prophet5);
        set_before.select(SourceEngineKind::Measured);
        set_before.apply_selection();

        let mut set_after = SourceEngineSlot::new(48_000.0);
        set_after.select(SourceEngineKind::Measured);
        set_after.apply_selection();
        set_after.set_measured_bank(MeasuredBankId::Prophet5);

        let mut other_bank = SourceEngineSlot::new(48_000.0);
        other_bank.select(SourceEngineKind::Measured);
        other_bank.apply_selection();

        for slot in [&mut set_before, &mut set_after, &mut other_bank] {
            set_test_patch(slot);
            slot.trigger_note(0, [[67.0; VOICES_PER_BLOCK]; 2]);
        }
        let expected = render::<256>(&mut set_after);
        assert_eq!(render::<256>(&mut set_before), expected);
        assert_ne!(render::<256>(&mut other_bank), expected);
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn measured_engine_applies_detune_and_keyboard_pitch_updates() {
        let mut slot = SourceEngineSlot::new(48_000.0);
        slot.select(SourceEngineKind::Measured);
        slot.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch), 24.0);
        slot.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune), 37.0);
        slot.set_note_frequency(VoicesVecF32::splat(noctum_core::tuning::midi_to_hz(60)));
        let mut context = noctum_core::create_render_context!();
        slot.update_control(None, &OscillatorModulation::default(), &mut context);
        let expected = noctum_core::tuning::midi_to_hz(60) * libm::exp2f(0.37 / 12.0);
        let actual = slot.osc1_frequency_hz().lane(0);
        assert!(
            (actual - expected).abs() < 0.02,
            "detuned frequency {actual}"
        );

        slot.trigger_note(0, [[48.0; VOICES_PER_BLOCK]; 2]);
        slot.update_control(None, &OscillatorModulation::default(), &mut context);
        let before = slot.osc1_frequency_hz().lane(0);
        let mut context = noctum_core::create_render_context!();
        slot.update_control(
            Some([[72.0; VOICES_PER_BLOCK]; 2]),
            &OscillatorModulation::default(),
            &mut context,
        );
        assert!(slot.osc1_frequency_hz().lane(0) > before);
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn oscillator_preview_matches_the_live_engine_path() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut preview = OscillatorPreview::new(
                sample_rate,
                SourceEngineKind::Measured,
                noctum_core::dsp::BandlimitingMethod::Blep,
                MeasuredBankId::Monologue,
            );
            preview.set_waveform(Waveform::Pulse);
            preview.set_shape(0.63);
            preview.set_frequency(220.0);
            preview.reset();

            let mut live = SourceEngineSlot::new(sample_rate);
            live.set_measured_bank(MeasuredBankId::Monologue);
            live.select(SourceEngineKind::Measured);
            live.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 1.0);
            live.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0);
            live.set_param(ParamId::hesper(HesperParam::Mix), 0.0);
            live.set_param(ParamId::hesper(HesperParam::SubLevel), 0.0);
            live.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.0);
            live.set_param(ParamId::hesper(HesperParam::Slop), 0.0);
            live.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset), 1.0);
            live.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::KeyTrack), 1.0);
            live.set_param(
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Pulse.index() as f32,
            );
            live.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.63);
            live.set_note_frequency(VoicesVecF32::splat(220.0));
            live.note_on(0, VoicesVecF32::splat(220.0));

            for _ in 0..256 {
                let mut preview_context = noctum_core::create_render_context!();
                let mut live_context = noctum_core::create_render_context!();
                let expected = {
                    live.update_control(None, &OscillatorModulation::default(), &mut live_context);
                    live.render_audio(&mut live_context)
                }
                .audio
                .lane(0);
                let actual = preview.next_sample(&mut preview_context);
                assert_eq!(expected.to_bits(), actual.to_bits(), "rate={sample_rate}");
            }
        }
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn monologue_v2_is_measured_across_qualified_and_core_rates() {
        for sample_rate in [24_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for (waveform, frequencies) in [
                (Waveform::Saw, [55.0, 440.0, 2_300.0]),
                (Waveform::SawTri, [55.0, 440.0, 1_200.0]),
                (Waveform::Triangle, [30.0, 220.0, 1_200.0]),
                (Waveform::Pulse, [30.0, 220.0, 1_200.0]),
            ] {
                let mut preview = OscillatorPreview::new(
                    sample_rate,
                    SourceEngineKind::Measured,
                    noctum_core::dsp::BandlimitingMethod::Blep,
                    MeasuredBankId::Monologue,
                );
                preview.set_waveform(waveform);
                for frequency in frequencies {
                    preview.set_frequency(frequency);
                    assert_eq!(
                        {
                            let mut context = noctum_core::create_render_context!();
                            preview.next_sample(&mut context);
                            preview.measured_support_status()
                        },
                        noctum_core::dsp::MeasuredSupportStatus::Measured,
                        "rate={sample_rate} waveform={waveform:?} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn prophet5_v2_is_measured_across_qualified_and_core_rates() {
        for sample_rate in [24_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for (waveform, frequencies) in [
                (Waveform::Saw, [55.0, 440.0, 1_200.0]),
                (Waveform::SawTri, [55.0, 440.0, 1_200.0]),
                (Waveform::Triangle, [30.0, 220.0, 1_200.0]),
                (Waveform::Pulse, [30.0, 220.0, 1_200.0]),
            ] {
                let mut preview = OscillatorPreview::new(
                    sample_rate,
                    SourceEngineKind::Measured,
                    noctum_core::dsp::BandlimitingMethod::Blep,
                    MeasuredBankId::Prophet5,
                );
                preview.set_waveform(waveform);
                for frequency in frequencies {
                    preview.set_frequency(frequency);
                    assert_eq!(
                        {
                            let mut context = noctum_core::create_render_context!();
                            preview.next_sample(&mut context);
                            preview.measured_support_status()
                        },
                        noctum_core::dsp::MeasuredSupportStatus::Measured,
                        "rate={sample_rate} waveform={waveform:?} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn compiled_banks_report_domain_status_across_captured_midi() {
        for (bank_id, max_hz) in [
            (
                MeasuredBankId::Monologue,
                noctum_core::MONOLOGUE_MEASURED_PROFILE.saw_max_hz,
            ),
            (
                MeasuredBankId::Prophet5,
                noctum_core::PROPHET5_MEASURED_PROFILE.saw_max_hz,
            ),
        ] {
            let mut preview = OscillatorPreview::new(
                48_000.0,
                SourceEngineKind::Measured,
                noctum_core::dsp::BandlimitingMethod::Blep,
                bank_id,
            );
            preview.set_waveform(Waveform::Saw);
            for midi in 16..=90 {
                let frequency = 440.0 * libm::exp2f((midi as f32 - 69.0) / 12.0);
                preview.set_frequency(frequency);
                let status = preview.measured_support_status();
                if frequency <= max_hz {
                    assert_eq!(
                        status,
                        noctum_core::dsp::MeasuredSupportStatus::Measured,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                } else if frequency < max_hz * libm::exp2f(1.0 / 12.0) {
                    assert_eq!(
                        status,
                        noctum_core::dsp::MeasuredSupportStatus::TransitionToFallback,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                } else {
                    assert_eq!(
                        status,
                        noctum_core::dsp::MeasuredSupportStatus::AboveCapturedRange,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn oscillator_preview_exposes_the_captured_range_transition() {
        let mut preview = OscillatorPreview::new(
            48_000.0,
            SourceEngineKind::Measured,
            noctum_core::dsp::BandlimitingMethod::Blep,
            MeasuredBankId::Monologue,
        );
        preview.set_waveform(Waveform::Pulse);
        preview.set_frequency(1_263.157_8 * libm::exp2f(0.5 / 12.0));
        assert_eq!(
            {
                let mut context = noctum_core::create_render_context!();
                preview.next_sample(&mut context);
                preview.measured_support_status()
            },
            noctum_core::dsp::MeasuredSupportStatus::TransitionToFallback
        );
        preview.set_frequency(1_263.157_8 * libm::exp2f(1.01 / 12.0));
        assert_eq!(
            {
                let mut context = noctum_core::create_render_context!();
                preview.next_sample(&mut context);
                preview.measured_support_status()
            },
            noctum_core::dsp::MeasuredSupportStatus::AboveCapturedRange
        );
    }

    #[cfg(feature = "engine-measured")]
    #[test]
    fn compiled_bank_selection_changes_measured_output() {
        fn configured(bank: super::MeasuredBankId) -> SourceEngineSlot {
            let mut slot = SourceEngineSlot::new(96_000.0);
            slot.set_measured_bank(bank);
            slot.select(SourceEngineKind::Measured);
            slot.set_param(
                ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Saw.index() as f32,
            );
            slot.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0);
            slot.set_param(ParamId::hesper(HesperParam::Mix), 0.0);
            slot.set_note_frequency(VoicesVecF32::splat(220.0));
            slot
        }

        let mut monologue = configured(super::MeasuredBankId::Monologue);
        let mut prophet5 = configured(super::MeasuredBankId::Prophet5);
        let mut maximum_difference = 0.0_f32;
        for _ in 0..512 {
            let mut monologue_context = noctum_core::create_render_context!();
            let mut prophet5_context = noctum_core::create_render_context!();
            let first = {
                monologue.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut monologue_context,
                );
                monologue.render_audio(&mut monologue_context)
            };
            let second = {
                prophet5.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut prophet5_context,
                );
                prophet5.render_audio(&mut prophet5_context)
            };
            maximum_difference =
                maximum_difference.max((first.audio.lane(0) - second.audio.lane(0)).abs());
        }

        assert!(maximum_difference > 1.0e-4);
    }

    #[test]
    fn stable_engine_and_bank_ids_round_trip_through_descriptors() {
        for &(id, engine) in SourceEngineKind::ALL {
            assert_eq!(SourceEngineKind::from_id(id), Some(engine));
        }
        assert_eq!(SourceEngineKind::from_id("unknown"), None);

        for &(id, bank) in super::MeasuredBankId::ALL {
            assert_eq!(super::MeasuredBankId::from_id(id), Some(bank));
        }
        assert_eq!(super::MeasuredBankId::from_id("unknown"), None);
    }

    #[test]
    fn engine_ids_written_by_earlier_versions_still_load() {
        #[cfg(feature = "engine-analog")]
        {
            let engine = SourceEngineKind::from_id("blep").expect("earlier analog id");
            assert_eq!(engine, SourceEngineKind::Analog);
            assert_eq!(engine.id(), "analog");
        }
        #[cfg(feature = "engine-measured")]
        {
            let engine = SourceEngineKind::from_id("wavetable").expect("earlier measured id");
            assert_eq!(engine, SourceEngineKind::Measured);
            assert_eq!(engine.id(), "measured");
        }
        for &(id, _) in SourceEngineKind::ALL {
            assert!(
                !matches!(id, "blep" | "wavetable"),
                "{id} is no longer written"
            );
        }
    }
}
