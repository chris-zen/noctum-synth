use synth_core::{
    sequencer::{MAX_ROWS, ParamTarget, Pattern, PatternRow},
    voice::block_layout::VoicesVecF32,
};
use synth_placement::audio_rate;

use crate::rev2::{
    ModSource, ModulationParam,
    patch::{
        AuxEnvelopeParams, DedicatedModSource, LFO_COUNT, LayerPatch, LfoParams,
        MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, ModMatrix, ModRoute,
    },
    units::SEQUENCED_PITCH_SEMITONES,
    voice::{VoiceDriver, param_mod},
};

const LFO_SOURCES: [ModSource; LFO_COUNT] = [
    ModSource::Lfo1,
    ModSource::Lfo2,
    ModSource::Lfo3,
    ModSource::Lfo4,
];

/// The LFOs' own destinations, envelope 3, the matrix and the pattern's rows.
const MAX_COMPILED_MOD_ROUTES: usize =
    LFO_COUNT + 1 + MOD_MATRIX_FREE_SLOT_COUNT + DedicatedModSource::COUNT + MAX_ROWS;

type CompiledModRoutes = heapless::Vec<CompiledModRoute, MAX_COMPILED_MOD_ROUTES>;

pub struct PatchModulation {
    matrix: ModMatrix,
    lfo_patch: [LfoParams; LFO_COUNT],
    aux: AuxEnvelopeParams,
    /// The parameter rows of the pattern, in order.
    pattern_routes: PatternRoutes,
    plan: ModulationExecutionPlan,
    defer_rebuild: bool,
}

impl PatchModulation {
    pub fn new(patch: &LayerPatch) -> Self {
        let pattern_routes = PatternRoutes::new();
        Self {
            matrix: patch.mod_matrix.clone(),
            lfo_patch: patch.lfos,
            aux: patch.aux_envelope,
            plan: ModulationExecutionPlan::compile(
                &patch.lfos,
                &patch.aux_envelope,
                &patch.mod_matrix,
                &pattern_routes,
            ),
            pattern_routes,
            defer_rebuild: false,
        }
    }

    pub(crate) fn plan(&self) -> &ModulationExecutionPlan {
        &self.plan
    }

    pub fn aux_amount(&self) -> f32 {
        self.aux.amount
    }

    pub fn apply_patch(&mut self, patch: &LayerPatch) {
        *self = Self::new(patch);
    }

    pub fn begin_patch_update(&mut self) {
        self.defer_rebuild = true;
    }

    pub fn finish_patch_update(&mut self) {
        self.defer_rebuild = false;
        self.rebuild();
    }

    /// Takes what the parameter rows of `pattern` do, and returns whether that
    /// changed. The first four are also the matrix sources Seq 1 to 4.
    pub(crate) fn set_pattern(&mut self, pattern: Option<&Pattern>) -> bool {
        let rows = pattern.map_or(&[][..], |pattern| &pattern.rows[..]);
        let routes = rows.iter().enumerate().filter_map(PatternRoute::of);
        if routes.clone().eq(self.pattern_routes.iter().copied()) {
            return false;
        }
        self.pattern_routes = routes.collect();
        self.refresh();
        true
    }

    pub fn set_mod_route(
        &mut self,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    ) {
        self.matrix.set(route, enabled, source, destination, amount);
        self.refresh();
    }

    pub fn set_mod_route_param(&mut self, route: ModRoute, parameter: ModulationParam) {
        self.matrix.set_param(route, parameter);
        self.refresh();
    }

    pub fn set_lfo_depth(&mut self, index: usize, depth: f32) {
        if let Some(params) = self.lfo_patch.get_mut(index) {
            params.depth = depth.clamp(0.0, 1.0);
            self.refresh();
        }
    }

    pub fn set_lfo_destination(&mut self, index: usize, destination: ModDestination) {
        if let Some(params) = self.lfo_patch.get_mut(index) {
            params.destination = destination;
            self.refresh();
        }
    }

    pub fn set_aux_destination(&mut self, destination: ModDestination) {
        self.aux.destination = destination;
        self.refresh();
    }

    pub fn set_aux_amount(&mut self, amount: f32) {
        self.aux.amount = amount.clamp(-1.0, 1.0);
        self.refresh();
    }

    fn refresh(&mut self) {
        if !self.defer_rebuild {
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        self.plan = ModulationExecutionPlan::compile(
            &self.lfo_patch,
            &self.aux,
            &self.matrix,
            &self.pattern_routes,
        );
    }

    #[cfg(test)]
    pub(crate) fn test_matrix_slot(&self, index: usize) -> crate::rev2::ModMatrixSlot {
        self.matrix.free_slots[index]
    }

    #[cfg(test)]
    pub(crate) fn test_plan_mut(&mut self) -> &mut ModulationExecutionPlan {
        &mut self.plan
    }
}

/// The parameter row, counted among those of the pattern, that `source` is.
const fn sequence_source(source: ModSource) -> Option<usize> {
    match source {
        ModSource::Seq1 => Some(0),
        ModSource::Seq2 => Some(1),
        ModSource::Seq3 => Some(2),
        ModSource::Seq4 => Some(3),
        _ => None,
    }
}

type PatternRoutes = heapless::Vec<PatternRoute, MAX_ROWS>;

/// What a parameter row of the pattern does.
#[derive(Clone, Copy, PartialEq)]
struct PatternRoute {
    /// Its place in the pattern.
    row: u8,
    destination: ModDestination,
    amount: f32,
}

impl PatternRoute {
    /// The route of a parameter row, also of one that moves nothing.
    fn of((row, settings): (usize, &PatternRow)) -> Option<Self> {
        let param = settings.settings.param()?;
        let destination = match param.target {
            ParamTarget::Destination(destination) => destination.try_into().ok(),
            ParamTarget::Off | ParamTarget::GlideTime { .. } => None,
        };
        Some(Self {
            row: row as u8,
            destination: destination.unwrap_or(ModDestination::Off),
            amount: param.amount.share(),
        })
    }
}

impl Default for PatchModulation {
    fn default() -> Self {
        Self::new(&LayerPatch::default())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ModSignalContext<'a> {
    pub performance: super::PerformanceModulation<'a>,
    pub velocities: VoicesVecF32,
    pub filter_env: VoicesVecF32,
    pub amp_env: VoicesVecF32,
    pub aux_env: VoicesVecF32,
    pub aux_signal: VoicesVecF32,
}

/// The routes of a patch in the order they run, worked out when it changes and
/// shared by all voice blocks of the layer.
pub(crate) struct ModulationExecutionPlan {
    /// Grouped by [`RouteStage`]. Those without a destination come last: they
    /// move nothing, but keep the LFOs running.
    routes: CompiledModRoutes,
    /// Where each stage ends in `routes`.
    stage_ends: [u8; RouteStage::COUNT],
    /// The amounts of the free slots, before routes move them.
    pub matrix_amounts: [VoicesVecF32; MOD_MATRIX_FREE_SLOT_COUNT],
    /// The LFOs whose output is needed.
    pub active_lfo_mask: u8,
    pub rate_target_mask: u8,
    pub depth_target_mask: u8,
}

impl ModulationExecutionPlan {
    fn compile(
        lfos: &[LfoParams; LFO_COUNT],
        aux: &AuxEnvelopeParams,
        matrix: &ModMatrix,
        pattern_routes: &PatternRoutes,
    ) -> Self {
        let mut plan = Self {
            routes: CompiledModRoutes::new(),
            stage_ends: [0; RouteStage::COUNT],
            matrix_amounts: matrix
                .free_slots
                .map(|slot| VoicesVecF32::splat(slot.amount)),
            active_lfo_mask: 0,
            rate_target_mask: 0,
            depth_target_mask: 0,
        };
        let mut routes = enabled_routes(matrix, pattern_routes);

        // A route does nothing at a zero amount, unless another one moves it.
        let mut moved_slots = 0u8;
        let mut note_moved_slot = |amount: f32, destination: ModDestination| {
            if amount != 0.0
                && let Some(slot) = param_mod::matrix_amount_slot(destination)
            {
                moved_slots |= 1 << slot;
            }
        };
        for lfo in lfos {
            note_moved_slot(lfo.depth, lfo.destination);
        }
        note_moved_slot(aux.amount, aux.destination);
        for route in &routes {
            note_moved_slot(route.amount, route.destination);
        }
        routes.retain(|route| {
            let is_moved = |slot: u8| moved_slots & (1 << slot) != 0;
            route.amount != 0.0 || route.matrix_slot.is_some_and(is_moved)
        });

        for (index, lfo) in lfos.iter().enumerate() {
            if lfo.depth != 0.0 {
                plan.active_lfo_mask |= 1 << index;
            }
        }
        for route in &routes {
            plan.active_lfo_mask |= lfo_depth_target_mask(route.destination);
        }

        for (index, lfo) in lfos.iter().enumerate() {
            if lfo.destination != ModDestination::Off && plan.active_lfo_mask & (1 << index) != 0 {
                plan.add(CompiledModRoute {
                    osc_freq_pitch_scale: OscFreqPitchScale::Lfo,
                    ..CompiledModRoute::new(
                        CompiledModSource::Standard(LFO_SOURCES[index]),
                        lfo.destination,
                        1.0,
                    )
                });
            }
        }
        if aux.destination != ModDestination::Off && aux.amount != 0.0 {
            plan.add(CompiledModRoute::new(
                CompiledModSource::AuxSignal,
                aux.destination,
                1.0,
            ));
        }
        for route in routes {
            plan.add(route);
        }
        plan
    }

    /// Whether the LFOs have to run.
    pub fn any_modulation(&self) -> bool {
        !self.routes.is_empty() || self.active_lfo_mask != 0
    }

    pub fn has_param_routes(&self) -> bool {
        self.stage_ends[RouteStage::Params as usize] > 0
    }

    pub fn routes(&self, stage: RouteStage) -> &[CompiledModRoute] {
        let stage = stage as usize;
        let start = if stage == 0 {
            0
        } else {
            self.stage_ends[stage - 1]
        };
        &self.routes[usize::from(start)..usize::from(self.stage_ends[stage])]
    }

    /// The LFO and the amount of the only route, if it goes from an LFO to the
    /// filter cutoff.
    pub fn single_lfo_to_cutoff(&self) -> Option<(usize, f32)> {
        let [route] = self.routes.as_slice() else {
            return None;
        };
        let CompiledModSource::Standard(source) = route.source else {
            return None;
        };
        if route.destination != ModDestination::FilterCutoff {
            return None;
        }
        Some((lfo_index(source)?, route.amount))
    }

    /// Puts `route` after the others of its stage.
    fn add(&mut self, route: CompiledModRoute) {
        if let CompiledModSource::Standard(source) = route.source
            && let Some(index) = lfo_index(source)
        {
            self.active_lfo_mask |= 1 << index;
        }
        self.rate_target_mask |= lfo_rate_target_mask(route.destination);
        self.depth_target_mask |= lfo_depth_target_mask(route.destination);

        let position = match RouteStage::of(route.destination) {
            Some(stage) => {
                let position = self.stage_ends[stage as usize];
                for end in &mut self.stage_ends[stage as usize..] {
                    *end += 1;
                }
                usize::from(position)
            }
            None => self.routes.len(),
        };
        let added = self.routes.insert(position, route);
        debug_assert!(added.is_ok());
    }
}

/// The routes of one kind of destination. Each stage sees what the ones before
/// it changed.
#[derive(Clone, Copy)]
pub(crate) enum RouteStage {
    /// The amounts of the free slots.
    MatrixAmounts,
    /// Envelope settings and oscillator slop.
    Params,
    /// The rates and depths of the LFOs.
    Lfos,
    /// Oscillators, filter, amplifier and effects.
    Voice,
}

impl RouteStage {
    const COUNT: usize = 4;

    fn of(destination: ModDestination) -> Option<Self> {
        if destination == ModDestination::Off {
            None
        } else if param_mod::matrix_amount_slot(destination).is_some() {
            Some(Self::MatrixAmounts)
        } else if param_mod::param_destination(destination).is_some() {
            Some(Self::Params)
        } else if lfo_rate_target_mask(destination) | lfo_depth_target_mask(destination) != 0 {
            Some(Self::Lfos)
        } else {
            Some(Self::Voice)
        }
    }
}

/// What the matrix and the pattern's rows switch on, also at a zero amount.
fn enabled_routes(matrix: &ModMatrix, pattern_routes: &PatternRoutes) -> CompiledModRoutes {
    let free = matrix
        .free_slots
        .iter()
        .enumerate()
        .filter(|(_, slot)| slot.enabled)
        .filter_map(|(index, slot)| {
            let source = match sequence_source(slot.source) {
                // Nothing if the pattern does not have the row.
                Some(row) => CompiledModSource::PatternRow(pattern_routes.get(row)?.row),
                None => CompiledModSource::Standard(slot.source),
            };
            Some(CompiledModRoute {
                matrix_slot: Some(index as u8),
                ..CompiledModRoute::new(source, slot.destination, slot.amount)
            })
        });
    let dedicated = DedicatedModSource::ALL
        .iter()
        .zip(&matrix.dedicated)
        .filter(|(_, slot)| slot.enabled)
        .map(|(source, slot)| {
            let source = CompiledModSource::Standard(source.source());
            CompiledModRoute::new(source, slot.destination, slot.amount)
        });
    let rows = pattern_routes
        .iter()
        .filter(|route| route.destination != ModDestination::Off)
        .map(|route| {
            let source = CompiledModSource::PatternDirect(route.row);
            CompiledModRoute::new(source, route.destination, route.amount)
        });
    free.chain(dedicated).chain(rows).collect()
}

fn lfo_index(source: ModSource) -> Option<usize> {
    LFO_SOURCES.iter().position(|lfo| *lfo == source)
}

fn lfo_rate_target_mask(destination: ModDestination) -> u8 {
    match destination {
        ModDestination::Lfo1Frequency => 1 << 0,
        ModDestination::Lfo2Frequency => 1 << 1,
        ModDestination::Lfo3Frequency => 1 << 2,
        ModDestination::Lfo4Frequency => 1 << 3,
        ModDestination::LfoAllFrequency => 0b1111,
        _ => 0,
    }
}

fn lfo_depth_target_mask(destination: ModDestination) -> u8 {
    match destination {
        ModDestination::Lfo1Amount => 1 << 0,
        ModDestination::Lfo2Amount => 1 << 1,
        ModDestination::Lfo3Amount => 1 << 2,
        ModDestination::Lfo4Amount => 1 << 3,
        ModDestination::LfoAllAmount => 0b1111,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum OscFreqPitchScale {
    #[default]
    Matrix,
    Lfo,
}

impl OscFreqPitchScale {
    pub(crate) fn semitones_at_full(self) -> f32 {
        match self {
            Self::Lfo => crate::rev2::units::LFO_OSC_FREQ_SEMITONES_AT_FULL,
            Self::Matrix => crate::rev2::units::MATRIX_OSC_FREQ_SEMITONES_AT_FULL,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CompiledModRoute {
    source: CompiledModSource,
    destination: ModDestination,
    amount: f32,
    osc_freq_pitch_scale: OscFreqPitchScale,
    /// The free slot it comes from, whose amount other routes can move.
    matrix_slot: Option<u8>,
}

impl CompiledModRoute {
    fn new(source: CompiledModSource, destination: ModDestination, amount: f32) -> Self {
        Self {
            source,
            destination,
            amount,
            osc_freq_pitch_scale: OscFreqPitchScale::Matrix,
            matrix_slot: None,
        }
    }

    /// The source times the amount, or `None` while that is zero in all voices.
    #[audio_rate]
    pub fn signal(
        self,
        block: &VoiceDriver,
        context: ModSignalContext,
        matrix_amounts: &[VoicesVecF32; MOD_MATRIX_FREE_SLOT_COUNT],
    ) -> Option<VoicesVecF32> {
        let amount = match self.matrix_slot {
            Some(slot) => matrix_amounts[usize::from(slot)],
            None => VoicesVecF32::splat(self.amount),
        };
        (amount != VoicesVecF32::ZERO).then(|| self.source_signal(block, context) * amount)
    }

    fn source_signal(self, block: &VoiceDriver, context: ModSignalContext) -> VoicesVecF32 {
        match self.source {
            CompiledModSource::Standard(source) => block.mod_source_signal(source, context),
            CompiledModSource::AuxSignal => context.aux_signal,
            CompiledModSource::PatternRow(row) => {
                VoicesVecF32::splat(context.performance.rows[usize::from(row)])
            }
            CompiledModSource::PatternDirect(row) => {
                self.sequence_signal(context.performance.rows[usize::from(row)])
            }
        }
    }

    /// A sequenced value at its destination. A pitch moves in half semitones per
    /// 125th of the range, whatever the depth of the matrix.
    fn sequence_signal(self, normalized: f32) -> VoicesVecF32 {
        let value = if self.destination.is_oscillator_pitch() {
            normalized * SEQUENCED_PITCH_SEMITONES
                / crate::rev2::units::MATRIX_OSC_FREQ_SEMITONES_AT_FULL
        } else {
            normalized
        };
        VoicesVecF32::splat(value)
    }

    pub fn destination(self) -> ModDestination {
        self.destination
    }

    pub fn osc_freq_pitch_scale(self) -> OscFreqPitchScale {
        self.osc_freq_pitch_scale
    }
}

#[derive(Clone, Copy)]
enum CompiledModSource {
    Standard(ModSource),
    AuxSignal,
    /// The value of a row of the pattern, as a matrix source.
    PatternRow(u8),
    /// The same on the row's own destination.
    PatternDirect(u8),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rev2::{LayerPatch, ModMatrixSlot};

    #[test]
    fn envelope_time_destinations_compile_to_param_routes() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Env3Attack,
            amount: -1.0,
        };
        let modulation = PatchModulation::new(&patch);
        assert_eq!(modulation.plan().routes(RouteStage::Params).len(), 1);
        assert_eq!(
            modulation.plan().routes(RouteStage::Params)[0].destination(),
            ModDestination::Env3Attack
        );
    }

    #[test]
    fn routes_keep_the_order_of_the_patch_inside_their_stage() {
        let mut patch = LayerPatch::default();
        let destinations = [
            ModDestination::Pan,
            ModDestination::Lfo1Frequency,
            ModDestination::Off,
            ModDestination::Env3Attack,
            ModDestination::FilterCutoff,
            ModDestination::Mod1Amount,
            ModDestination::OscSlop,
            ModDestination::LfoAllAmount,
        ];
        for (slot, destination) in patch.mod_matrix.free_slots.iter_mut().zip(destinations) {
            *slot = ModMatrixSlot {
                enabled: true,
                source: ModSource::Dc,
                destination,
                amount: 0.5,
            };
        }
        patch.mod_matrix.dedicated[0].enabled = true;
        patch.mod_matrix.dedicated[0].destination = ModDestination::Pan;
        patch.mod_matrix.dedicated[0].amount = 0.5;

        let modulation = PatchModulation::new(&patch);
        for (stage, expected) in [
            (RouteStage::MatrixAmounts, &[ModDestination::Mod1Amount][..]),
            (
                RouteStage::Params,
                &[ModDestination::Env3Attack, ModDestination::OscSlop],
            ),
            (
                RouteStage::Lfos,
                &[ModDestination::Lfo1Frequency, ModDestination::LfoAllAmount],
            ),
            (
                RouteStage::Voice,
                &[
                    ModDestination::Pan,
                    ModDestination::FilterCutoff,
                    ModDestination::Pan,
                ],
            ),
        ] {
            let routes = modulation.plan().routes(stage).iter();
            assert!(
                routes
                    .map(|route| route.destination())
                    .eq(expected.iter().copied())
            );
        }
    }

    #[test]
    fn zero_amount_slot_compiles_when_amount_is_modulated() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::FilterCutoff,
            amount: 0.0,
        };
        patch.mod_matrix.free_slots[1] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Mod1Amount,
            amount: 0.5,
        };
        let modulation = PatchModulation::new(&patch);
        assert_eq!(modulation.plan().routes(RouteStage::Voice).len(), 1);
        assert_eq!(
            modulation.plan().routes(RouteStage::Voice)[0].matrix_slot,
            Some(0)
        );
        assert_eq!(modulation.plan().routes(RouteStage::MatrixAmounts).len(), 1);
        assert_eq!(
            modulation.plan().routes(RouteStage::MatrixAmounts)[0].destination(),
            ModDestination::Mod1Amount
        );
    }

    #[test]
    fn zero_amount_slot_without_amount_route_stays_uncompiled() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::FilterCutoff,
            amount: 0.0,
        };
        let modulation = PatchModulation::new(&patch);
        assert!(modulation.plan().routes(RouteStage::Voice).is_empty());
        assert!(!modulation.plan().any_modulation());
    }

    #[test]
    fn a_new_amount_leaves_a_muted_route_muted_in_patch_and_voices() {
        let mut patch = LayerPatch::default();
        for route in [
            ModRoute::Free(0),
            ModRoute::Dedicated(DedicatedModSource::ModWheel),
        ] {
            patch.set_modulation(
                route,
                false,
                ModSource::Lfo1,
                ModDestination::FilterCutoff,
                0.25,
            );
        }
        let mut modulation = PatchModulation::new(&patch);
        for route in [
            ModRoute::Free(0),
            ModRoute::Dedicated(DedicatedModSource::ModWheel),
        ] {
            patch.set_modulation_param(route, ModulationParam::Amount(0.5));
            modulation.set_mod_route_param(route, ModulationParam::Amount(0.5));
        }

        assert!(!patch.mod_matrix.free_slots[0].enabled);
        assert!(!patch.mod_matrix.dedicated[0].enabled);
        assert!(!modulation.plan().any_modulation());
    }

    #[test]
    fn a_source_and_a_destination_switch_a_route_on() {
        let mut patch = LayerPatch::default();
        let route = ModRoute::Free(0);

        patch.set_modulation_param(route, ModulationParam::Source(ModSource::Lfo1));
        assert!(!patch.mod_matrix.free_slots[0].enabled);
        patch.set_modulation_param(
            route,
            ModulationParam::Destination(ModDestination::FilterCutoff),
        );
        assert!(patch.mod_matrix.free_slots[0].enabled);
    }
}
