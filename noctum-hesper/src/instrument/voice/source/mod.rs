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
    dsp::{BandlimitingMethod, DEFAULT_BANDLIMITING_METHOD, Waveform},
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
/// variant per architecture. The analog engines share
/// [`HesperParam`] because they have the same controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceParam {
    Hesper(HesperParam),
}

/// What a voice needs from the engine that produces its source signal.
///
/// An engine owns its parameters: [`Self::ParamId`] names them and
/// [`Self::param`] says which patch-wide addresses reach it. Settings that are
/// not parameters, such as the band-limiting method,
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

/// The cost-reduced copy of the analog Rev2 engine.
#[cfg(feature = "engine-analog-fast")]
pub type AnalogFastEngine = hesper_fast::HesperFastEngine;

/// Stable, session-level source engine selection.
///
/// A kind names how the sound is made and whose architecture it follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceEngineKind {
    #[cfg(feature = "engine-analog")]
    Analog,
    #[cfg(feature = "engine-analog-fast")]
    AnalogFast,
}

impl SourceEngineKind {
    pub const ALL: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "engine-analog")]
        ("analog", Self::Analog),
        #[cfg(feature = "engine-analog-fast")]
        ("analog-fast", Self::AnalogFast),
    ];

    /// Ids written by earlier versions; read by [`Self::from_id`], never written.
    const LEGACY_IDS: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "engine-analog")]
        ("blep", Self::Analog),
        #[cfg(feature = "engine-analog")]
        ("analog-rev2", Self::Analog),
    ];

    pub const fn id(self) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => "analog",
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
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => "Analog Fast",
        }
    }

    /// Kinds there are, with or without this build's.
    pub(crate) const KIND_COUNT: usize = Self::KIND_NAMES.len();
    const KIND_NAMES: [&'static str; 2] = ["Analog", "Analog Fast"];

    /// The kind's number, which is the same in every build.
    pub(crate) const fn index(self) -> usize {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => 0,
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => 1,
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
        #[cfg(not(feature = "engine-analog"))]
        Self::AnalogFast
    }

    pub const fn blep_methods(self) -> &'static [BandlimitingMethod] {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => BandlimitingMethod::ALL,
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => BandlimitingMethod::ALL,
        }
    }

    /// The engine together with the variant it is set to, as shown in a list.
    pub const fn selection_name(self, blep_method: BandlimitingMethod) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog")]
            Self::Analog => match blep_method {
                BandlimitingMethod::Blep => "Analog Rev2 (Table BLEP)",
                BandlimitingMethod::PolyBlep => "Analog Rev2 (PolyBLEP / PolyBLAMP)",
            },
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast => match blep_method {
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
    #[cfg(feature = "engine-analog-fast")]
    AnalogFast(AnalogFastEngine),
}

/// Runs `$body` on the engine in the slot, whichever kind it is.
macro_rules! with_engine {
    ($slot_engine:expr, $engine:ident => $body:expr) => {
        match $slot_engine {
            #[cfg(feature = "engine-analog")]
            Engine::Analog($engine) => $body,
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
        Self {
            engine: Engine::build(
                kind,
                sample_rate,
                block_index,
                #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
                blep_method,
            ),
            requested: kind,
            sample_rate,
            block_index,
            #[cfg(any(feature = "engine-analog", feature = "engine-analog-fast"))]
            blep_method,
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
    ) -> Self {
        match kind {
            #[cfg(feature = "engine-analog")]
            SourceEngineKind::Analog => {
                let mut engine = AnalogEngine::new_seeded(sample_rate, block_index);
                engine.set_bandlimiting_method(blep_method);
                Self::Analog(engine)
            }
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
            #[cfg(feature = "engine-analog-fast")]
            Self::AnalogFast(_) => SourceEngineKind::AnalogFast,
        }
    }

    /// Takes over from the engine this one replaces. Engines of the same
    /// architecture hand over their settings and pitch directly.
    fn continue_from(&mut self, previous: &Self) {
        #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
        match (&mut *self, previous) {
            (Self::AnalogFast(next), Self::Analog(previous)) => next.continue_from(previous),
            (Self::Analog(next), Self::AnalogFast(previous)) => next.continue_from_fast(previous),
            _ => {}
        }
        #[cfg(not(all(feature = "engine-analog", feature = "engine-analog-fast")))]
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
    ) -> Self {
        let mut slot = SourceEngineSlot::new(sample_rate);
        slot.set_blep_method(blep_method);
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
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "engine-analog")]
    use super::OscillatorPreview;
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

    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
    #[test]
    fn engine_selection_is_applied_only_on_a_control_tick() {
        let mut slot = SourceEngineSlot::new(48_000.0);
        let mut reference = SourceEngineSlot::new(48_000.0);
        let mut context = noctum_core::create_render_context!();
        for engine in [&mut slot, &mut reference] {
            engine.set_note_frequency(VoicesVecF32::splat(220.0));
            engine.update_control(None, &OscillatorModulation::default(), &mut context);
        }
        slot.select(SourceEngineKind::AnalogFast);
        assert_eq!(slot.requested(), SourceEngineKind::AnalogFast);
        for _ in 0..32 {
            assert_eq!(
                slot.render_audio(&mut context).audio,
                reference.render_audio(&mut context).audio
            );
        }
        assert_eq!(slot.engine.kind(), SourceEngineKind::Analog);
        slot.update_control(None, &OscillatorModulation::default(), &mut context);
        assert_eq!(slot.engine.kind(), SourceEngineKind::AnalogFast);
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

    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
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
        switched.select(SourceEngineKind::AnalogFast);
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

    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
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

    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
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

    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
    #[test]
    fn a_replacing_engine_takes_over_settings_and_pitch() {
        let mut slot = SourceEngineSlot::new(48_000.0);
        set_test_patch(&mut slot);
        slot.trigger_note(0, [[67.0; VOICES_PER_BLOCK]; 2]);
        render::<64>(&mut slot);
        let settings = slot.params().clone();
        let pitch = slot.osc1_frequency_hz();

        slot.select(SourceEngineKind::AnalogFast);
        render::<1>(&mut slot);

        assert_eq!(slot.engine.kind(), SourceEngineKind::AnalogFast);
        assert_eq!(*slot.params(), settings);
        assert_eq!(slot.osc1_frequency_hz(), pitch);
    }

    /// Returning to an engine builds it again: it sounds like one that was
    /// never replaced, given the same settings and note, and it has the
    /// band-limiting method that was set while it was out of the slot.
    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
    #[test]
    fn an_engine_selected_again_starts_fresh_with_its_remembered_settings() {
        let method = noctum_core::dsp::BandlimitingMethod::PolyBlep;
        let note = [[67.0; VOICES_PER_BLOCK]; 2];

        let mut switched = SourceEngineSlot::new(48_000.0);
        set_test_patch(&mut switched);
        switched.trigger_note(0, note);
        render::<64>(&mut switched);
        switched.select(SourceEngineKind::AnalogFast);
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

    #[cfg(feature = "engine-analog")]
    #[test]
    fn oscillator_preview_matches_the_live_engine_path() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for &method in SourceEngineKind::Analog.blep_methods() {
                let mut preview =
                    OscillatorPreview::new(sample_rate, SourceEngineKind::Analog, method);
                preview.set_waveform(Waveform::Pulse);
                preview.set_shape(0.63);
                preview.set_frequency(220.0);
                preview.reset();

                let mut live = SourceEngineSlot::new(sample_rate);
                live.set_blep_method(method);
                live.select(SourceEngineKind::Analog);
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
                        live.update_control(
                            None,
                            &OscillatorModulation::default(),
                            &mut live_context,
                        );
                        live.render_audio(&mut live_context)
                    }
                    .audio
                    .lane(0);
                    let actual = preview.next_sample(&mut preview_context);
                    assert_eq!(
                        expected.to_bits(),
                        actual.to_bits(),
                        "rate={sample_rate} {method:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn stable_engine_ids_round_trip_through_descriptors() {
        for &(id, engine) in SourceEngineKind::ALL {
            assert_eq!(SourceEngineKind::from_id(id), Some(engine));
        }
        assert_eq!(SourceEngineKind::from_id("unknown"), None);
    }

    #[test]
    fn engine_ids_written_by_earlier_versions_still_load() {
        #[cfg(feature = "engine-analog")]
        {
            let engine = SourceEngineKind::from_id("blep").expect("earlier analog id");
            assert_eq!(engine, SourceEngineKind::Analog);
            assert_eq!(engine.id(), "analog");
        }
        for &(id, _) in SourceEngineKind::ALL {
            assert!(id != "blep", "{id} is no longer written");
        }
    }
}
