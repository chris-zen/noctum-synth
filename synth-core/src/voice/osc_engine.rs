//! Retained owner for complete pre-filter oscillator engines.
//!
//! Engine parameters and selection are requested first, then applied on control
//! ticks. Dormant sources retain their audio state without being rendered.

#[cfg(feature = "osc-blep")]
use core::ops::{Deref, DerefMut};

use crate::{
    ParamId,
    dsp::{BandlimitingMethod, Waveform, WavetableSupportStatus},
    patch::LayerPatch,
    profiling::RenderContext,
};

use super::{
    block_layout::VoicesVecF32,
    keyboard_pitch::KeyboardSemitones,
    oscillators::{OscillatorModulation, Oscillators, OscillatorsOutput},
};

#[cfg(feature = "osc-wavetable")]
mod wavetable_banks;

#[cfg(feature = "osc-wavetable")]
pub use wavetable_banks::{MONOLOGUE_WAVETABLE_BANK_PROFILE, PROPHET5_WAVETABLE_BANK_PROFILE};

/// Stable, session-level oscillator engine selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OscillatorEngineType {
    #[cfg(feature = "osc-blep")]
    Blep,
    #[cfg(feature = "osc-wavetable")]
    Wavetable,
}

impl OscillatorEngineType {
    pub const ALL: &'static [(&'static str, Self)] = &[
        #[cfg(feature = "osc-blep")]
        ("blep", Self::Blep),
        #[cfg(feature = "osc-wavetable")]
        ("wavetable", Self::Wavetable),
    ];

    pub const fn id(self) -> &'static str {
        match self {
            #[cfg(feature = "osc-blep")]
            Self::Blep => "blep",
            #[cfg(feature = "osc-wavetable")]
            Self::Wavetable => "wavetable",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find_map(|&(candidate_id, engine)| (candidate_id == id).then_some(engine))
    }

    pub const fn name(self) -> &'static str {
        match self {
            #[cfg(feature = "osc-blep")]
            Self::Blep => "BLEP",
            #[cfg(feature = "osc-wavetable")]
            Self::Wavetable => "Measured Wavetable",
        }
    }

    pub const fn default_engine() -> Self {
        #[cfg(feature = "osc-blep")]
        return Self::Blep;
        #[cfg(all(not(feature = "osc-blep"), feature = "osc-wavetable"))]
        Self::Wavetable
    }

    pub const fn blep_methods(self) -> &'static [BandlimitingMethod] {
        match self {
            #[cfg(feature = "osc-blep")]
            Self::Blep => BandlimitingMethod::ALL,
            #[cfg(feature = "osc-wavetable")]
            Self::Wavetable => &[],
        }
    }

    pub const fn wavetable_banks(self) -> &'static [(&'static str, BankId)] {
        match self {
            #[cfg(feature = "osc-blep")]
            Self::Blep => &[],
            #[cfg(feature = "osc-wavetable")]
            Self::Wavetable => BankId::ALL,
        }
    }

    pub const fn selection_name(
        self,
        _blep_method: BandlimitingMethod,
        _bank: BankId,
    ) -> &'static str {
        match self {
            #[cfg(feature = "osc-blep")]
            Self::Blep => _blep_method.name(),
            #[cfg(feature = "osc-wavetable")]
            Self::Wavetable => _bank.name(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BankId {
    Monologue,
    Prophet5,
}

impl BankId {
    pub const ALL: &'static [(&'static str, Self)] =
        &[("monologue", Self::Monologue), ("prophet5", Self::Prophet5)];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Monologue => "monologue",
            Self::Prophet5 => "prophet5",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find_map(|&(candidate_id, bank)| (candidate_id == id).then_some(bank))
    }

    #[cfg(feature = "osc-wavetable")]
    pub fn compiled_bank(self) -> crate::dsp::WavetableBank {
        wavetable_banks::bank(self)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Monologue => "Wavetable (Monologue)",
            Self::Prophet5 => "Wavetable (Prophet-5 V)",
        }
    }
}

/// Complete production BLEP source section: Osc 1/2, sub, noise, mix, sync,
/// and their private state.
#[cfg(feature = "osc-blep")]
pub struct BlepEngine {
    section: Oscillators,
    method: BandlimitingMethod,
}

#[cfg(feature = "osc-blep")]
impl BlepEngine {
    fn new(sample_rate: f32, block_index: usize) -> Self {
        let method = default_blep_method();
        let mut section = Oscillators::new_seeded(sample_rate, block_index);
        section.set_bandlimiting_method(method);
        Self { section, method }
    }

    pub const fn method(&self) -> BandlimitingMethod {
        self.method
    }

    pub fn set_method(&mut self, method: BandlimitingMethod) {
        if self.method == method {
            return;
        }
        self.section.set_bandlimiting_method(method);
        self.method = method;
    }
}

const fn default_blep_method() -> BandlimitingMethod {
    #[cfg(feature = "oscillator-polyblep")]
    return BandlimitingMethod::PolyBlep;
    #[cfg(not(feature = "oscillator-polyblep"))]
    BandlimitingMethod::Blep
}

#[cfg(feature = "osc-blep")]
impl Deref for BlepEngine {
    type Target = Oscillators;

    fn deref(&self) -> &Self::Target {
        &self.section
    }
}

#[cfg(feature = "osc-blep")]
impl DerefMut for BlepEngine {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.section
    }
}

#[cfg(feature = "osc-wavetable")]
pub struct WavetableEngine {
    section: Oscillators<
        crate::dsp::oscillator::wavetable::Wavetable<
            { crate::voice::block_layout::BLOCK_REGISTERS },
        >,
    >,
    bank: BankId,
}

#[cfg(feature = "osc-wavetable")]
impl WavetableEngine {
    fn new(sample_rate: f32, block_index: usize) -> Self {
        let bank = BankId::Monologue;
        Self {
            section: Oscillators::new_wavetable_seeded(
                sample_rate,
                wavetable_banks::bank(bank),
                block_index,
            ),
            bank,
        }
    }

    pub const fn bank(&self) -> BankId {
        self.bank
    }

    pub fn set_bank(&mut self, bank: BankId) {
        if self.bank == bank {
            return;
        }
        self.section.set_wavetable_bank(wavetable_banks::bank(bank));
        self.bank = bank;
    }

    pub fn support_status(&self) -> WavetableSupportStatus {
        self.section.wavetable_support_status()
    }
}

/// One retained owner per voice block. Engine selection does not reconstruct
/// the concrete engine or discard its phase/history.
pub struct OscillatorEngines {
    requested: OscillatorEngineType,
    selected: OscillatorEngineType,
    #[cfg(feature = "osc-blep")]
    blep: BlepEngine,
    #[cfg(feature = "osc-wavetable")]
    wavetable: WavetableEngine,
}

macro_rules! selected {
    ($owner:expr, $method:ident($($argument:expr),* $(,)?)) => {
        match $owner.selected {
            #[cfg(feature = "osc-blep")]
            OscillatorEngineType::Blep => $owner.blep.section.$method($($argument),*),
            #[cfg(feature = "osc-wavetable")]
            OscillatorEngineType::Wavetable => $owner.wavetable.section.$method($($argument),*),
        }
    };
}

macro_rules! broadcast {
    ($owner:expr, $method:ident($($argument:expr),* $(,)?)) => {{
        #[cfg(feature = "osc-blep")]
        $owner.blep.section.$method($($argument),*);
        #[cfg(feature = "osc-wavetable")]
        $owner.wavetable.section.$method($($argument),*);
    }};
}

impl OscillatorEngines {
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    pub fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        Self {
            requested: OscillatorEngineType::default_engine(),
            selected: OscillatorEngineType::default_engine(),
            #[cfg(feature = "osc-blep")]
            blep: BlepEngine::new(sample_rate, block_index),
            #[cfg(feature = "osc-wavetable")]
            wavetable: WavetableEngine::new(sample_rate, block_index),
        }
    }

    /// Requested engine selection; becomes audible at the next control update.
    pub const fn requested(&self) -> OscillatorEngineType {
        self.requested
    }

    pub fn select(&mut self, next: OscillatorEngineType) {
        self.requested = next;
    }

    fn apply_selection(&mut self) {
        let next = self.requested;
        if self.selected == next {
            return;
        }
        #[cfg(all(feature = "osc-blep", feature = "osc-wavetable"))]
        match (self.selected, next) {
            (OscillatorEngineType::Blep, OscillatorEngineType::Wavetable) => self
                .wavetable
                .section
                .synchronize_runtime_from(&self.blep.section),
            (OscillatorEngineType::Wavetable, OscillatorEngineType::Blep) => self
                .blep
                .section
                .synchronize_runtime_from(&self.wavetable.section),
            _ => {}
        }
        self.selected = next;
    }

    pub const fn blep_method(&self) -> BandlimitingMethod {
        #[cfg(feature = "osc-blep")]
        return self.blep.method();
        #[cfg(not(feature = "osc-blep"))]
        default_blep_method()
    }

    pub fn set_blep_method(&mut self, method: BandlimitingMethod) {
        #[cfg(feature = "osc-blep")]
        self.blep.set_method(method);
        #[cfg(not(feature = "osc-blep"))]
        let _ = method;
    }

    pub const fn wavetable_bank(&self) -> BankId {
        #[cfg(feature = "osc-wavetable")]
        return self.wavetable.bank();
        #[cfg(not(feature = "osc-wavetable"))]
        BankId::Monologue
    }

    pub fn set_wavetable_bank(&mut self, bank: BankId) {
        #[cfg(feature = "osc-wavetable")]
        self.wavetable.set_bank(bank);
        #[cfg(not(feature = "osc-wavetable"))]
        let _ = bank;
    }

    pub fn wavetable_support_status(&self) -> WavetableSupportStatus {
        match self.selected {
            #[cfg(feature = "osc-blep")]
            OscillatorEngineType::Blep => WavetableSupportStatus::Measured,
            #[cfg(feature = "osc-wavetable")]
            OscillatorEngineType::Wavetable => self.wavetable.support_status(),
        }
    }

    #[cfg(test)]
    pub(crate) fn params(&self) -> &crate::voice::oscillators::RequestedParams {
        selected!(self, params())
    }

    pub fn osc1_frequency_hz(&self) -> VoicesVecF32 {
        selected!(self, osc1_frequency_hz())
    }

    pub fn apply_params(&mut self, patch: &LayerPatch) {
        broadcast!(self, apply_params(patch));
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        #[cfg(not(feature = "osc-blep"))]
        let handled = false;
        #[cfg(feature = "osc-blep")]
        let handled = self.blep.section.set_param(id, value);
        #[cfg(feature = "osc-wavetable")]
        let handled = self.wavetable.section.set_param(id, value) || handled;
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
    pub fn render_audio(&mut self, context: &mut RenderContext<'_>) -> OscillatorsOutput {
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

    pub fn set_osc1_enabled(&mut self, value: bool) {
        broadcast!(self, set_osc1_enabled(value));
    }

    pub fn set_osc2_enabled(&mut self, value: bool) {
        broadcast!(self, set_osc2_enabled(value));
    }

    pub fn set_osc1_waveform(&mut self, value: Waveform) {
        broadcast!(self, set_osc1_waveform(value));
    }

    pub fn set_osc2_waveform(&mut self, value: Waveform) {
        broadcast!(self, set_osc2_waveform(value));
    }

    pub fn set_osc1_frequency_semitones(&mut self, value: f32) {
        broadcast!(self, set_osc1_frequency_semitones(value));
    }

    pub fn set_osc2_frequency_semitones(&mut self, value: f32) {
        broadcast!(self, set_osc2_frequency_semitones(value));
    }

    pub fn set_osc1_fine_tune_cents(&mut self, value: f32) {
        broadcast!(self, set_osc1_fine_tune_cents(value));
    }

    pub fn set_osc2_fine_tune_cents(&mut self, value: f32) {
        broadcast!(self, set_osc2_fine_tune_cents(value));
    }

    pub fn set_osc1_shape_mod(&mut self, value: f32) {
        broadcast!(self, set_osc1_shape_mod(value));
    }

    pub fn set_osc2_shape_mod(&mut self, value: f32) {
        broadcast!(self, set_osc2_shape_mod(value));
    }

    pub fn set_osc1_note_reset(&mut self, value: bool) {
        broadcast!(self, set_osc1_note_reset(value));
    }

    pub fn set_osc2_note_reset(&mut self, value: bool) {
        broadcast!(self, set_osc2_note_reset(value));
    }

    pub fn set_osc1_keyboard_on(&mut self, value: bool) {
        broadcast!(self, set_osc1_keyboard_on(value));
    }

    pub fn set_osc2_keyboard_on(&mut self, value: bool) {
        broadcast!(self, set_osc2_keyboard_on(value));
    }

    pub fn set_sync(&mut self, value: bool) {
        broadcast!(self, set_sync(value));
    }

    pub fn set_mix(&mut self, value: f32) {
        broadcast!(self, set_mix(value));
    }

    pub fn set_sub_octave(&mut self, value: f32) {
        broadcast!(self, set_sub_octave(value));
    }

    pub fn set_noise(&mut self, value: f32) {
        broadcast!(self, set_noise(value));
    }

    pub fn set_slop(&mut self, value: f32) {
        broadcast!(self, set_slop(value));
    }
}

/// Isolated single-oscillator renderer used by desktop analysis views.
/// Selection and DSP both go through the same retained engine owner as live audio.
pub struct OscillatorPreview {
    engines: OscillatorEngines,
    frequency_hz: f32,
}

impl OscillatorPreview {
    pub fn new(
        sample_rate: f32,
        engine: OscillatorEngineType,
        blep_method: BandlimitingMethod,
        bank: BankId,
    ) -> Self {
        let mut engines = OscillatorEngines::new(sample_rate);
        engines.set_blep_method(blep_method);
        engines.set_wavetable_bank(bank);
        engines.select(engine);
        engines.set_osc1_enabled(true);
        engines.set_osc2_enabled(false);
        engines.set_mix(0.0);
        engines.set_sub_octave(0.0);
        engines.set_noise(0.0);
        engines.set_slop(0.0);
        engines.set_osc1_note_reset(true);
        engines.set_osc1_keyboard_on(true);
        Self {
            engines,
            frequency_hz: 440.0,
        }
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.engines.set_osc1_waveform(waveform);
    }

    pub fn set_shape(&mut self, shape: f32) {
        self.engines.set_osc1_shape_mod(shape);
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

    pub fn wavetable_support_status(&self) -> WavetableSupportStatus {
        self.engines.wavetable_support_status()
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "osc-wavetable")]
    use super::{BankId, OscillatorPreview};
    use super::{OscillatorEngineType, OscillatorEngines};
    use crate::{
        dsp::Waveform,
        voice::block_layout::{VOICES_PER_BLOCK, VoicesVecF32},
        voice::oscillators::{OscillatorModulation, Oscillators},
    };

    #[cfg(all(feature = "osc-blep", feature = "osc-wavetable"))]
    #[test]
    fn engine_selection_is_applied_only_on_a_control_tick() {
        let mut owner = OscillatorEngines::new(48_000.0);
        let mut reference = OscillatorEngines::new(48_000.0);
        let mut context = crate::create_render_context!();
        for engine in [&mut owner, &mut reference] {
            engine.set_note_frequency(VoicesVecF32::splat(220.0));
            engine.update_control(None, &OscillatorModulation::default(), &mut context);
        }
        owner.select(OscillatorEngineType::Wavetable);
        assert_eq!(owner.requested(), OscillatorEngineType::Wavetable);
        for _ in 0..32 {
            assert_eq!(
                owner.render_audio(&mut context).audio,
                reference.render_audio(&mut context).audio
            );
        }
        assert_eq!(owner.selected, OscillatorEngineType::Blep);
        owner.update_control(None, &OscillatorModulation::default(), &mut context);
        assert_eq!(owner.selected, OscillatorEngineType::Wavetable);
        assert_eq!(owner.osc1_frequency_hz(), reference.osc1_frequency_hz());
    }

    #[test]
    #[cfg(feature = "osc-blep")]
    fn blep_owner_is_bit_identical_to_the_existing_section() {
        let mut reference = Oscillators::new(48_000.0);
        let mut owner = OscillatorEngines::new(48_000.0);
        reference.set_osc1_waveform(Waveform::Saw);
        reference.set_osc2_waveform(Waveform::Pulse);
        reference.set_osc1_shape_mod(0.23);
        reference.set_osc2_shape_mod(0.67);
        reference.set_mix(0.41);
        reference.set_sub_octave(0.2);
        reference.set_note_frequency(VoicesVecF32::splat(220.0));
        owner.set_osc1_waveform(Waveform::Saw);
        owner.set_osc2_waveform(Waveform::Pulse);
        owner.set_osc1_shape_mod(0.23);
        owner.set_osc2_shape_mod(0.67);
        owner.set_mix(0.41);
        owner.set_sub_octave(0.2);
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
    #[cfg(feature = "osc-blep")]
    fn changing_blep_method_retains_the_engine_and_phase() {
        let mut reference = Oscillators::new(48_000.0);
        let mut owner = OscillatorEngines::new(48_000.0);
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

    #[cfg(feature = "osc-wavetable")]
    #[test]
    fn wavetable_bank_round_trip_retains_phase_history() {
        fn configured() -> OscillatorEngines {
            let mut owner = OscillatorEngines::new(96_000.0);
            owner.select(OscillatorEngineType::Wavetable);
            owner.set_osc1_waveform(Waveform::Pulse);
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
        changed.set_wavetable_bank(BankId::Prophet5);
        changed.set_wavetable_bank(BankId::Monologue);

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
                "bank round trip discarded wavetable phase history"
            );
        }
    }

    #[cfg(all(feature = "osc-blep", feature = "osc-wavetable"))]
    #[test]
    fn engine_switch_synchronizes_keyboard_pitch_without_discarding_blep_history() {
        fn configured() -> OscillatorEngines {
            let mut owner = OscillatorEngines::new(48_000.0);
            owner.set_osc1_frequency_semitones(24.0);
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
        switched.select(OscillatorEngineType::Wavetable);
        assert_eq!(switched.osc1_frequency_hz(), pitch_before);
        switched.select(OscillatorEngineType::Blep);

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

    #[cfg(feature = "osc-wavetable")]
    #[test]
    fn wavetable_engine_applies_detune_and_keyboard_pitch_updates() {
        let mut owner = OscillatorEngines::new(48_000.0);
        owner.select(OscillatorEngineType::Wavetable);
        owner.set_osc1_frequency_semitones(24.0);
        owner.set_osc1_fine_tune_cents(37.0);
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

    #[cfg(feature = "osc-wavetable")]
    #[test]
    fn oscillator_preview_matches_the_live_engine_path() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut preview = OscillatorPreview::new(
                sample_rate,
                OscillatorEngineType::Wavetable,
                crate::dsp::BandlimitingMethod::Blep,
                BankId::Monologue,
            );
            preview.set_waveform(Waveform::Pulse);
            preview.set_shape(0.63);
            preview.set_frequency(220.0);
            preview.reset();

            let mut live = OscillatorEngines::new(sample_rate);
            live.set_wavetable_bank(BankId::Monologue);
            live.select(OscillatorEngineType::Wavetable);
            live.set_osc1_enabled(true);
            live.set_osc2_enabled(false);
            live.set_mix(0.0);
            live.set_sub_octave(0.0);
            live.set_noise(0.0);
            live.set_slop(0.0);
            live.set_osc1_note_reset(true);
            live.set_osc1_keyboard_on(true);
            live.set_osc1_waveform(Waveform::Pulse);
            live.set_osc1_shape_mod(0.63);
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

    #[cfg(feature = "osc-wavetable")]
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
                    OscillatorEngineType::Wavetable,
                    crate::dsp::BandlimitingMethod::Blep,
                    BankId::Monologue,
                );
                preview.set_waveform(waveform);
                for frequency in frequencies {
                    preview.set_frequency(frequency);
                    assert_eq!(
                        {
                            let mut context = crate::create_render_context!();
                            preview.next_sample(&mut context);
                            preview.wavetable_support_status()
                        },
                        crate::dsp::WavetableSupportStatus::Measured,
                        "rate={sample_rate} waveform={waveform:?} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "osc-wavetable")]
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
                    OscillatorEngineType::Wavetable,
                    crate::dsp::BandlimitingMethod::Blep,
                    BankId::Prophet5,
                );
                preview.set_waveform(waveform);
                for frequency in frequencies {
                    preview.set_frequency(frequency);
                    assert_eq!(
                        {
                            let mut context = crate::create_render_context!();
                            preview.next_sample(&mut context);
                            preview.wavetable_support_status()
                        },
                        crate::dsp::WavetableSupportStatus::Measured,
                        "rate={sample_rate} waveform={waveform:?} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "osc-wavetable")]
    #[test]
    fn compiled_banks_report_domain_status_across_captured_midi() {
        for (bank_id, max_hz) in [
            (
                BankId::Monologue,
                crate::MONOLOGUE_WAVETABLE_BANK_PROFILE.saw_max_hz,
            ),
            (
                BankId::Prophet5,
                crate::PROPHET5_WAVETABLE_BANK_PROFILE.saw_max_hz,
            ),
        ] {
            let mut preview = OscillatorPreview::new(
                48_000.0,
                OscillatorEngineType::Wavetable,
                crate::dsp::BandlimitingMethod::Blep,
                bank_id,
            );
            preview.set_waveform(Waveform::Saw);
            for midi in 16..=90 {
                let frequency = 440.0 * libm::exp2f((midi as f32 - 69.0) / 12.0);
                preview.set_frequency(frequency);
                let status = preview.wavetable_support_status();
                if frequency <= max_hz {
                    assert_eq!(
                        status,
                        crate::dsp::WavetableSupportStatus::Measured,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                } else if frequency < max_hz * libm::exp2f(1.0 / 12.0) {
                    assert_eq!(
                        status,
                        crate::dsp::WavetableSupportStatus::TransitionToFallback,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                } else {
                    assert_eq!(
                        status,
                        crate::dsp::WavetableSupportStatus::AboveCapturedRange,
                        "bank={bank_id:?} midi={midi} frequency={frequency}"
                    );
                }
            }
        }
    }

    #[cfg(feature = "osc-wavetable")]
    #[test]
    fn oscillator_preview_exposes_the_captured_range_transition() {
        let mut preview = OscillatorPreview::new(
            48_000.0,
            OscillatorEngineType::Wavetable,
            crate::dsp::BandlimitingMethod::Blep,
            BankId::Monologue,
        );
        preview.set_waveform(Waveform::Pulse);
        preview.set_frequency(1_263.157_8 * libm::exp2f(0.5 / 12.0));
        assert_eq!(
            {
                let mut context = crate::create_render_context!();
                preview.next_sample(&mut context);
                preview.wavetable_support_status()
            },
            crate::dsp::WavetableSupportStatus::TransitionToFallback
        );
        preview.set_frequency(1_263.157_8 * libm::exp2f(1.01 / 12.0));
        assert_eq!(
            {
                let mut context = crate::create_render_context!();
                preview.next_sample(&mut context);
                preview.wavetable_support_status()
            },
            crate::dsp::WavetableSupportStatus::AboveCapturedRange
        );
    }

    #[cfg(feature = "osc-wavetable")]
    #[test]
    fn compiled_bank_selection_changes_wavetable_output() {
        fn configured(bank: super::BankId) -> OscillatorEngines {
            let mut owner = OscillatorEngines::new(96_000.0);
            owner.set_wavetable_bank(bank);
            owner.select(OscillatorEngineType::Wavetable);
            owner.set_osc1_waveform(Waveform::Saw);
            owner.set_osc2_enabled(false);
            owner.set_mix(0.0);
            owner.set_note_frequency(VoicesVecF32::splat(220.0));
            owner
        }

        let mut monologue = configured(super::BankId::Monologue);
        let mut prophet5 = configured(super::BankId::Prophet5);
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
        for &(id, engine) in OscillatorEngineType::ALL {
            assert_eq!(OscillatorEngineType::from_id(id), Some(engine));
        }
        assert_eq!(OscillatorEngineType::from_id("unknown"), None);

        for &(id, bank) in super::BankId::ALL {
            assert_eq!(super::BankId::from_id(id), Some(bank));
        }
        assert_eq!(super::BankId::from_id("unknown"), None);
    }
}
