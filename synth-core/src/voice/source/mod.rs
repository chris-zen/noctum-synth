//! Source engines: everything that produces a voice block's signal before
//! the filter.
//!
//! Three layers are involved:
//!
//! 1. `crate::dsp::oscillator`: one oscillator, vectorised over the lanes of
//!    a block.
//! 2. An engine, such as [`Rev2Engine`]: the oscillators, sub oscillator,
//!    noise, mix and sync of one synthesizer architecture. Every engine
//!    implements [`SourceEngine`] and defines its own parameters.
//! 3. [`SourceEngineSlot`] (this module): the engines compiled into the
//!    build, and which of them is heard.
//!
//! Parameters are written to every engine, so a newly selected one already
//! has the patch. Notes, control updates and rendering go to the selected
//! engine only; the others keep their state without being rendered. A
//! selection is requested first and takes effect on the next control tick.

pub(crate) mod rev2;

use crate::{
    ParamId,
    dsp::{BandlimitingMethod, MeasuredBankId, MeasuredSupportStatus, Waveform},
    patch::LayerPatch,
    profiling::RenderContext,
};

use super::{block_layout::VoicesVecF32, keyboard_pitch::KeyboardSemitones};

pub use rev2::{OscillatorModulation, OscillatorParams, Rev2Engine, Rev2Param, SourceOutput};

/// A parameter of the source engine.
///
/// Each engine architecture defines its own parameters, so there is one
/// variant per architecture. The analog and measured Rev2 engines share
/// [`Rev2Param`] because they have the same controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceParam {
    Rev2(Rev2Param),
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
/// their own parameter enum, as [`Rev2Param::Osc`] does.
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
#[cfg(feature = "engine-analog-rev2")]
pub type AnalogRev2Engine = Rev2Engine;

/// The Rev2 architecture with measured oscillators.
#[cfg(feature = "engine-measured-rev2")]
pub type MeasuredRev2Engine =
    Rev2Engine<crate::dsp::MeasuredOscillator<{ crate::voice::block_layout::BLOCK_REGISTERS }>>;

/// Stable, session-level source engine selection.
///
/// A kind names how the sound is made and whose architecture it follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceEngineKind {
    #[cfg(feature = "engine-analog-rev2")]
    AnalogRev2,
    #[cfg(feature = "engine-measured-rev2")]
    MeasuredRev2,
}

impl SourceEngineKind {
    pub const ALL: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "engine-analog-rev2")]
        ("analog-rev2", Self::AnalogRev2),
        #[cfg(feature = "engine-measured-rev2")]
        ("measured-rev2", Self::MeasuredRev2),
    ];

    /// Ids written by earlier versions; read by [`Self::from_id`], never written.
    const LEGACY_IDS: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "engine-analog-rev2")]
        ("blep", Self::AnalogRev2),
        #[cfg(feature = "engine-measured-rev2")]
        ("wavetable", Self::MeasuredRev2),
    ];

    pub const fn id(self) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog-rev2")]
            Self::AnalogRev2 => "analog-rev2",
            #[cfg(feature = "engine-measured-rev2")]
            Self::MeasuredRev2 => "measured-rev2",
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
            #[cfg(feature = "engine-analog-rev2")]
            Self::AnalogRev2 => "Analog Rev2",
            #[cfg(feature = "engine-measured-rev2")]
            Self::MeasuredRev2 => "Measured Rev2",
        }
    }

    pub const fn default_engine() -> Self {
        #[cfg(feature = "engine-analog-rev2")]
        return Self::AnalogRev2;
        #[cfg(all(not(feature = "engine-analog-rev2"), feature = "engine-measured-rev2"))]
        Self::MeasuredRev2
    }

    pub const fn blep_methods(self) -> &'static [BandlimitingMethod] {
        match self {
            #[cfg(feature = "engine-analog-rev2")]
            Self::AnalogRev2 => BandlimitingMethod::ALL,
            #[cfg(feature = "engine-measured-rev2")]
            Self::MeasuredRev2 => &[],
        }
    }

    pub const fn measured_banks(self) -> &'static [(&'static str, MeasuredBankId)] {
        match self {
            #[cfg(feature = "engine-analog-rev2")]
            Self::AnalogRev2 => &[],
            #[cfg(feature = "engine-measured-rev2")]
            Self::MeasuredRev2 => MeasuredBankId::ALL,
        }
    }

    /// The engine together with the variant it is set to, as shown in a list.
    pub const fn selection_name(
        self,
        _blep_method: BandlimitingMethod,
        _bank: MeasuredBankId,
    ) -> &'static str {
        match self {
            #[cfg(feature = "engine-analog-rev2")]
            Self::AnalogRev2 => match _blep_method {
                BandlimitingMethod::Blep => "Analog Rev2 (Table BLEP)",
                BandlimitingMethod::PolyBlep => "Analog Rev2 (PolyBLEP / PolyBLAMP)",
            },
            #[cfg(feature = "engine-measured-rev2")]
            Self::MeasuredRev2 => match _bank {
                MeasuredBankId::Monologue => "Measured Rev2 (Monologue)",
                MeasuredBankId::Prophet5 => "Measured Rev2 (Prophet-5 V)",
            },
        }
    }
}

const fn default_blep_method() -> BandlimitingMethod {
    #[cfg(feature = "oscillator-polyblep")]
    return BandlimitingMethod::PolyBlep;
    #[cfg(not(feature = "oscillator-polyblep"))]
    BandlimitingMethod::Blep
}

/// The source engines of one voice block. Selecting another engine does
/// not rebuild it or discard its phase and history.
pub struct SourceEngineSlot {
    requested: SourceEngineKind,
    selected: SourceEngineKind,
    #[cfg(feature = "engine-analog-rev2")]
    analog: AnalogRev2Engine,
    #[cfg(feature = "engine-analog-rev2")]
    blep_method: BandlimitingMethod,
    #[cfg(feature = "engine-measured-rev2")]
    measured: MeasuredRev2Engine,
    #[cfg(feature = "engine-measured-rev2")]
    measured_bank: MeasuredBankId,
}

macro_rules! selected {
    ($owner:expr, $method:ident($($argument:expr),* $(,)?)) => {
        match $owner.selected {
            #[cfg(feature = "engine-analog-rev2")]
            SourceEngineKind::AnalogRev2 => $owner.analog.$method($($argument),*),
            #[cfg(feature = "engine-measured-rev2")]
            SourceEngineKind::MeasuredRev2 => $owner.measured.$method($($argument),*),
        }
    };
}

macro_rules! broadcast {
    ($owner:expr, $method:ident($($argument:expr),* $(,)?)) => {{
        #[cfg(feature = "engine-analog-rev2")]
        $owner.analog.$method($($argument),*);
        #[cfg(feature = "engine-measured-rev2")]
        $owner.measured.$method($($argument),*);
    }};
}

impl SourceEngineSlot {
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    pub fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        #[cfg(feature = "engine-analog-rev2")]
        let blep_method = default_blep_method();
        #[cfg(feature = "engine-analog-rev2")]
        let mut analog = AnalogRev2Engine::new_seeded(sample_rate, block_index);
        #[cfg(feature = "engine-analog-rev2")]
        analog.set_bandlimiting_method(blep_method);
        #[cfg(feature = "engine-measured-rev2")]
        let measured_bank = MeasuredBankId::Monologue;
        Self {
            requested: SourceEngineKind::default_engine(),
            selected: SourceEngineKind::default_engine(),
            #[cfg(feature = "engine-analog-rev2")]
            analog,
            #[cfg(feature = "engine-analog-rev2")]
            blep_method,
            #[cfg(feature = "engine-measured-rev2")]
            measured: MeasuredRev2Engine::new_measured_seeded(
                sample_rate,
                measured_bank.compiled_bank(),
                block_index,
            ),
            #[cfg(feature = "engine-measured-rev2")]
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

    fn apply_selection(&mut self) {
        let next = self.requested;
        if self.selected == next {
            return;
        }
        #[cfg(all(feature = "engine-analog-rev2", feature = "engine-measured-rev2"))]
        match (self.selected, next) {
            (SourceEngineKind::AnalogRev2, SourceEngineKind::MeasuredRev2) => {
                self.measured.synchronize_runtime_from(&self.analog)
            }
            (SourceEngineKind::MeasuredRev2, SourceEngineKind::AnalogRev2) => {
                self.analog.synchronize_runtime_from(&self.measured)
            }
            _ => {}
        }
        self.selected = next;
    }

    pub const fn blep_method(&self) -> BandlimitingMethod {
        #[cfg(feature = "engine-analog-rev2")]
        return self.blep_method;
        #[cfg(not(feature = "engine-analog-rev2"))]
        default_blep_method()
    }

    pub fn set_blep_method(&mut self, method: BandlimitingMethod) {
        #[cfg(feature = "engine-analog-rev2")]
        if self.blep_method != method {
            self.analog.set_bandlimiting_method(method);
            self.blep_method = method;
        }
        #[cfg(not(feature = "engine-analog-rev2"))]
        let _ = method;
    }

    pub const fn measured_bank(&self) -> MeasuredBankId {
        #[cfg(feature = "engine-measured-rev2")]
        return self.measured_bank;
        #[cfg(not(feature = "engine-measured-rev2"))]
        MeasuredBankId::Monologue
    }

    pub fn set_measured_bank(&mut self, bank: MeasuredBankId) {
        #[cfg(feature = "engine-measured-rev2")]
        if self.measured_bank != bank {
            self.measured.set_measured_bank(bank.compiled_bank());
            self.measured_bank = bank;
        }
        #[cfg(not(feature = "engine-measured-rev2"))]
        let _ = bank;
    }

    pub fn measured_support_status(&self) -> MeasuredSupportStatus {
        match self.selected {
            #[cfg(feature = "engine-analog-rev2")]
            SourceEngineKind::AnalogRev2 => MeasuredSupportStatus::Measured,
            #[cfg(feature = "engine-measured-rev2")]
            SourceEngineKind::MeasuredRev2 => self.measured.measured_support_status(),
        }
    }

    #[cfg(test)]
    pub(crate) fn params(&self) -> &rev2::RequestedParams {
        selected!(self, params())
    }

    pub fn osc1_frequency_hz(&self) -> VoicesVecF32 {
        selected!(self, osc1_frequency_hz())
    }

    pub fn apply_params(&mut self, patch: &LayerPatch) {
        broadcast!(self, apply_params(patch));
    }

    /// Routes a parameter to every engine that has it. Returns whether any
    /// engine uses it.
    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        #[cfg(not(feature = "engine-analog-rev2"))]
        let handled = false;
        #[cfg(feature = "engine-analog-rev2")]
        let handled = set_engine_param(&mut self.analog, id, value);
        #[cfg(feature = "engine-measured-rev2")]
        let handled = set_engine_param(&mut self.measured, id, value) || handled;
        handled
    }

    /// Applies keyboard pitch changes, pitch modulation, and shape modulation; call once per control tick.
    pub fn update_control(
        &mut self,
        keyboard: Option<KeyboardSemitones>,
        modulation: &OscillatorModulation,
        context: &mut RenderContext<'_>,
    ) {
        self.apply_selection();
        selected!(self, update_control(keyboard, modulation, context));
    }

    /// Renders one audio sample from the last applied control state.
    pub fn render_audio(&mut self, context: &mut RenderContext<'_>) -> SourceOutput {
        selected!(self, render_audio(context))
    }

    pub fn set_note_frequency(&mut self, frequency: VoicesVecF32) {
        selected!(self, set_note_frequency(frequency));
    }

    pub fn note_on(&mut self, lane: usize, frequency: VoicesVecF32) {
        selected!(self, note_on(lane, frequency));
    }

    pub(crate) fn trigger_note(&mut self, lane: usize, keyboard: KeyboardSemitones) {
        selected!(self, trigger_note(lane, keyboard));
    }

    pub(crate) fn set_keyboard_pitch(&mut self, keyboard: KeyboardSemitones) {
        selected!(self, set_keyboard_pitch(keyboard));
    }
}

fn set_engine_param<Engine: SourceEngine>(engine: &mut Engine, id: ParamId, value: f32) -> bool {
    Engine::param(id).is_some_and(|param| engine.set_param(param, value))
}

/// Isolated single-oscillator renderer used by desktop analysis views.
/// Selection and DSP both go through the same retained engine owner as live audio.
pub struct OscillatorPreview {
    engines: SourceEngineSlot,
    frequency_hz: f32,
}

impl OscillatorPreview {
    pub fn new(
        sample_rate: f32,
        engine: SourceEngineKind,
        blep_method: BandlimitingMethod,
        bank: MeasuredBankId,
    ) -> Self {
        let mut engines = SourceEngineSlot::new(sample_rate);
        engines.set_blep_method(blep_method);
        engines.set_measured_bank(bank);
        engines.select(engine);
        for (id, value) in [
            (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Enabled), 1.0),
            (ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 0.0),
            (ParamId::rev2(Rev2Param::Mix), 0.0),
            (ParamId::rev2(Rev2Param::SubLevel), 0.0),
            (ParamId::rev2(Rev2Param::NoiseLevel), 0.0),
            (ParamId::rev2(Rev2Param::Slop), 0.0),
            (ParamId::rev2_osc(OscSlot::Osc1, OscParam::NoteReset), 1.0),
            (ParamId::rev2_osc(OscSlot::Osc1, OscParam::KeyTrack), 1.0),
        ] {
            engines.set_param(id, value);
        }
        Self {
            engines,
            frequency_hz: 440.0,
        }
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.engines.set_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
            waveform.index() as f32,
        );
    }

    pub fn set_shape(&mut self, shape: f32) {
        self.engines
            .set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Shape), shape);
    }

    pub fn set_frequency(&mut self, frequency_hz: f32) {
        self.frequency_hz = frequency_hz.max(0.0);
        self.engines
            .set_note_frequency(VoicesVecF32::splat(self.frequency_hz));
    }

    pub fn reset(&mut self) {
        self.engines
            .note_on(0, VoicesVecF32::splat(self.frequency_hz));
    }

    pub fn next_sample(&mut self, context: &mut RenderContext<'_>) -> f32 {
        self.engines
            .update_control(None, &OscillatorModulation::default(), context);
        self.engines.render_audio(context).audio.lane(0)
    }

    pub fn measured_support_status(&self) -> MeasuredSupportStatus {
        self.engines.measured_support_status()
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "engine-measured-rev2")]
    use super::{MeasuredBankId, OscillatorPreview};
    use super::{SourceEngineKind, SourceEngineSlot};
    #[cfg(feature = "engine-analog-rev2")]
    use crate::voice::source::{Rev2Engine, SourceEngine};
    use crate::{
        OscParam, OscSlot, ParamId, Rev2Param,
        dsp::Waveform,
        voice::block_layout::{VOICES_PER_BLOCK, VoicesVecF32},
        voice::source::OscillatorModulation,
    };

    #[cfg(all(feature = "engine-analog-rev2", feature = "engine-measured-rev2"))]
    #[test]
    fn engine_selection_is_applied_only_on_a_control_tick() {
        let mut owner = SourceEngineSlot::new(48_000.0);
        let mut reference = SourceEngineSlot::new(48_000.0);
        let mut context = crate::create_render_context!();
        for engine in [&mut owner, &mut reference] {
            engine.set_note_frequency(VoicesVecF32::splat(220.0));
            engine.update_control(None, &OscillatorModulation::default(), &mut context);
        }
        owner.select(SourceEngineKind::MeasuredRev2);
        assert_eq!(owner.requested(), SourceEngineKind::MeasuredRev2);
        for _ in 0..32 {
            assert_eq!(
                owner.render_audio(&mut context).audio,
                reference.render_audio(&mut context).audio
            );
        }
        assert_eq!(owner.selected, SourceEngineKind::AnalogRev2);
        owner.update_control(None, &OscillatorModulation::default(), &mut context);
        assert_eq!(owner.selected, SourceEngineKind::MeasuredRev2);
        assert_eq!(owner.osc1_frequency_hz(), reference.osc1_frequency_hz());
    }

    #[test]
    #[cfg(feature = "engine-analog-rev2")]
    fn blep_owner_is_bit_identical_to_the_existing_section() {
        let mut reference = Rev2Engine::new(48_000.0);
        let mut owner = SourceEngineSlot::new(48_000.0);
        reference.set_param(
            Rev2Param::Osc(OscSlot::Osc1, OscParam::Waveform),
            Waveform::Saw.index() as f32,
        );
        reference.set_param(
            Rev2Param::Osc(OscSlot::Osc2, OscParam::Waveform),
            Waveform::Pulse.index() as f32,
        );
        reference.set_param(Rev2Param::Osc(OscSlot::Osc1, OscParam::Shape), 0.23);
        reference.set_param(Rev2Param::Osc(OscSlot::Osc2, OscParam::Shape), 0.67);
        reference.set_param(Rev2Param::Mix, 0.41);
        reference.set_param(Rev2Param::SubLevel, 0.2);
        reference.set_note_frequency(VoicesVecF32::splat(220.0));
        owner.set_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
            Waveform::Saw.index() as f32,
        );
        owner.set_param(
            ParamId::rev2_osc(OscSlot::Osc2, OscParam::Waveform),
            Waveform::Pulse.index() as f32,
        );
        owner.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Shape), 0.23);
        owner.set_param(ParamId::rev2_osc(OscSlot::Osc2, OscParam::Shape), 0.67);
        owner.set_param(ParamId::rev2(Rev2Param::Mix), 0.41);
        owner.set_param(ParamId::rev2(Rev2Param::SubLevel), 0.2);
        owner.set_note_frequency(VoicesVecF32::splat(220.0));

        for _ in 0..512 {
            let mut reference_context = crate::create_render_context!();
            let mut owner_context = crate::create_render_context!();
            let reference = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let owned = {
                owner.update_control(None, &OscillatorModulation::default(), &mut owner_context);
                owner.render_audio(&mut owner_context)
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
    #[cfg(feature = "engine-analog-rev2")]
    fn changing_blep_method_retains_the_engine_and_phase() {
        let mut reference = Rev2Engine::new(48_000.0);
        let mut owner = SourceEngineSlot::new(48_000.0);
        reference.set_note_frequency(VoicesVecF32::splat(220.0));
        owner.set_note_frequency(VoicesVecF32::splat(220.0));
        for _ in 0..127 {
            let mut reference_context = crate::create_render_context!();
            let mut owner_context = crate::create_render_context!();
            let _ = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let _ = {
                owner.update_control(None, &OscillatorModulation::default(), &mut owner_context);
                owner.render_audio(&mut owner_context)
            };
        }

        reference.set_bandlimiting_method(crate::dsp::BandlimitingMethod::PolyBlep);
        owner.set_blep_method(crate::dsp::BandlimitingMethod::PolyBlep);
        assert_eq!(
            owner.blep_method(),
            crate::dsp::BandlimitingMethod::PolyBlep
        );
        for _ in 0..32 {
            let mut reference_context = crate::create_render_context!();
            let mut owner_context = crate::create_render_context!();
            let expected = {
                reference.update_control(
                    None,
                    &OscillatorModulation::default(),
                    &mut reference_context,
                );
                reference.render_audio(&mut reference_context)
            };
            let actual = {
                owner.update_control(None, &OscillatorModulation::default(), &mut owner_context);
                owner.render_audio(&mut owner_context)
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

    #[cfg(feature = "engine-measured-rev2")]
    #[test]
    fn measured_bank_round_trip_retains_phase_history() {
        fn configured() -> SourceEngineSlot {
            let mut owner = SourceEngineSlot::new(96_000.0);
            owner.select(SourceEngineKind::MeasuredRev2);
            owner.set_param(
                ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Pulse.index() as f32,
            );
            owner.set_note_frequency(VoicesVecF32::splat(220.0));
            owner
        }

        let mut reference = configured();
        let mut changed = configured();
        for _ in 0..127 {
            let mut reference_context = crate::create_render_context!();
            let mut changed_context = crate::create_render_context!();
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
            let mut reference_context = crate::create_render_context!();
            let mut changed_context = crate::create_render_context!();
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

    #[cfg(all(feature = "engine-analog-rev2", feature = "engine-measured-rev2"))]
    #[test]
    fn engine_switch_synchronizes_keyboard_pitch_without_discarding_blep_history() {
        fn configured() -> SourceEngineSlot {
            let mut owner = SourceEngineSlot::new(48_000.0);
            owner.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Pitch), 24.0);
            owner.trigger_note(0, [[72.0; VOICES_PER_BLOCK]; 2]);
            owner
        }

        let mut reference = configured();
        let mut switched = configured();
        for _ in 0..128 {
            let mut reference_context = crate::create_render_context!();
            let mut switched_context = crate::create_render_context!();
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
        switched.select(SourceEngineKind::MeasuredRev2);
        assert_eq!(switched.osc1_frequency_hz(), pitch_before);
        switched.select(SourceEngineKind::AnalogRev2);

        let mut reference_context = crate::create_render_context!();
        let mut switched_context = crate::create_render_context!();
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
            "select-away/select-back discarded retained BLEP history"
        );
    }

    #[cfg(feature = "engine-measured-rev2")]
    #[test]
    fn measured_engine_applies_detune_and_keyboard_pitch_updates() {
        let mut owner = SourceEngineSlot::new(48_000.0);
        owner.select(SourceEngineKind::MeasuredRev2);
        owner.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Pitch), 24.0);
        owner.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::FineTune), 37.0);
        owner.set_note_frequency(VoicesVecF32::splat(crate::tuning::midi_to_hz(60)));
        let mut context = crate::create_render_context!();
        owner.update_control(None, &OscillatorModulation::default(), &mut context);
        let expected = crate::tuning::midi_to_hz(60) * libm::exp2f(0.37 / 12.0);
        let actual = owner.osc1_frequency_hz().lane(0);
        assert!(
            (actual - expected).abs() < 0.02,
            "detuned frequency {actual}"
        );

        owner.trigger_note(0, [[48.0; VOICES_PER_BLOCK]; 2]);
        owner.update_control(None, &OscillatorModulation::default(), &mut context);
        let before = owner.osc1_frequency_hz().lane(0);
        let mut context = crate::create_render_context!();
        owner.update_control(
            Some([[72.0; VOICES_PER_BLOCK]; 2]),
            &OscillatorModulation::default(),
            &mut context,
        );
        assert!(owner.osc1_frequency_hz().lane(0) > before);
    }

    #[cfg(feature = "engine-measured-rev2")]
    #[test]
    fn oscillator_preview_matches_the_live_engine_path() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut preview = OscillatorPreview::new(
                sample_rate,
                SourceEngineKind::MeasuredRev2,
                crate::dsp::BandlimitingMethod::Blep,
                MeasuredBankId::Monologue,
            );
            preview.set_waveform(Waveform::Pulse);
            preview.set_shape(0.63);
            preview.set_frequency(220.0);
            preview.reset();

            let mut live = SourceEngineSlot::new(sample_rate);
            live.set_measured_bank(MeasuredBankId::Monologue);
            live.select(SourceEngineKind::MeasuredRev2);
            live.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Enabled), 1.0);
            live.set_param(ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 0.0);
            live.set_param(ParamId::rev2(Rev2Param::Mix), 0.0);
            live.set_param(ParamId::rev2(Rev2Param::SubLevel), 0.0);
            live.set_param(ParamId::rev2(Rev2Param::NoiseLevel), 0.0);
            live.set_param(ParamId::rev2(Rev2Param::Slop), 0.0);
            live.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::NoteReset), 1.0);
            live.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::KeyTrack), 1.0);
            live.set_param(
                ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Pulse.index() as f32,
            );
            live.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Shape), 0.63);
            live.set_note_frequency(VoicesVecF32::splat(220.0));
            live.note_on(0, VoicesVecF32::splat(220.0));

            for _ in 0..256 {
                let mut preview_context = crate::create_render_context!();
                let mut live_context = crate::create_render_context!();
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

    #[cfg(feature = "engine-measured-rev2")]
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
                    SourceEngineKind::MeasuredRev2,
                    crate::dsp::BandlimitingMethod::Blep,
                    MeasuredBankId::Monologue,
                );
                preview.set_waveform(waveform);
                for frequency in frequencies {
                    preview.set_frequency(frequency);
                    assert_eq!(
                        {
                            let mut context = crate::create_render_context!();
                            preview.next_sample(&mut context);
                            preview.measured_support_status()
                        },
                        crate::dsp::MeasuredSupportStatus::Measured,
                        "rate={sample_rate} waveform={waveform:?} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "engine-measured-rev2")]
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
                    SourceEngineKind::MeasuredRev2,
                    crate::dsp::BandlimitingMethod::Blep,
                    MeasuredBankId::Prophet5,
                );
                preview.set_waveform(waveform);
                for frequency in frequencies {
                    preview.set_frequency(frequency);
                    assert_eq!(
                        {
                            let mut context = crate::create_render_context!();
                            preview.next_sample(&mut context);
                            preview.measured_support_status()
                        },
                        crate::dsp::MeasuredSupportStatus::Measured,
                        "rate={sample_rate} waveform={waveform:?} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "engine-measured-rev2")]
    #[test]
    fn compiled_banks_report_domain_status_across_captured_midi() {
        for (bank_id, max_hz) in [
            (
                MeasuredBankId::Monologue,
                crate::MONOLOGUE_MEASURED_PROFILE.saw_max_hz,
            ),
            (
                MeasuredBankId::Prophet5,
                crate::PROPHET5_MEASURED_PROFILE.saw_max_hz,
            ),
        ] {
            let mut preview = OscillatorPreview::new(
                48_000.0,
                SourceEngineKind::MeasuredRev2,
                crate::dsp::BandlimitingMethod::Blep,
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
                        crate::dsp::MeasuredSupportStatus::Measured,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                } else if frequency < max_hz * libm::exp2f(1.0 / 12.0) {
                    assert_eq!(
                        status,
                        crate::dsp::MeasuredSupportStatus::TransitionToFallback,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                } else {
                    assert_eq!(
                        status,
                        crate::dsp::MeasuredSupportStatus::AboveCapturedRange,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "engine-measured-rev2")]
    #[test]
    fn oscillator_preview_exposes_the_captured_range_transition() {
        let mut preview = OscillatorPreview::new(
            48_000.0,
            SourceEngineKind::MeasuredRev2,
            crate::dsp::BandlimitingMethod::Blep,
            MeasuredBankId::Monologue,
        );
        preview.set_waveform(Waveform::Pulse);
        preview.set_frequency(1_263.157_8 * libm::exp2f(0.5 / 12.0));
        assert_eq!(
            {
                let mut context = crate::create_render_context!();
                preview.next_sample(&mut context);
                preview.measured_support_status()
            },
            crate::dsp::MeasuredSupportStatus::TransitionToFallback
        );
        preview.set_frequency(1_263.157_8 * libm::exp2f(1.01 / 12.0));
        assert_eq!(
            {
                let mut context = crate::create_render_context!();
                preview.next_sample(&mut context);
                preview.measured_support_status()
            },
            crate::dsp::MeasuredSupportStatus::AboveCapturedRange
        );
    }

    #[cfg(feature = "engine-measured-rev2")]
    #[test]
    fn compiled_bank_selection_changes_measured_output() {
        fn configured(bank: super::MeasuredBankId) -> SourceEngineSlot {
            let mut owner = SourceEngineSlot::new(96_000.0);
            owner.set_measured_bank(bank);
            owner.select(SourceEngineKind::MeasuredRev2);
            owner.set_param(
                ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
                Waveform::Saw.index() as f32,
            );
            owner.set_param(ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 0.0);
            owner.set_param(ParamId::rev2(Rev2Param::Mix), 0.0);
            owner.set_note_frequency(VoicesVecF32::splat(220.0));
            owner
        }

        let mut monologue = configured(super::MeasuredBankId::Monologue);
        let mut prophet5 = configured(super::MeasuredBankId::Prophet5);
        let mut maximum_difference = 0.0_f32;
        for _ in 0..512 {
            let mut monologue_context = crate::create_render_context!();
            let mut prophet5_context = crate::create_render_context!();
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
        #[cfg(feature = "engine-analog-rev2")]
        {
            let engine = SourceEngineKind::from_id("blep").expect("earlier analog id");
            assert_eq!(engine, SourceEngineKind::AnalogRev2);
            assert_eq!(engine.id(), "analog-rev2");
        }
        #[cfg(feature = "engine-measured-rev2")]
        {
            let engine = SourceEngineKind::from_id("wavetable").expect("earlier measured id");
            assert_eq!(engine, SourceEngineKind::MeasuredRev2);
            assert_eq!(engine.id(), "measured-rev2");
        }
        for &(id, _) in SourceEngineKind::ALL {
            assert!(
                !matches!(id, "blep" | "wavetable"),
                "{id} is no longer written"
            );
        }
    }
}
