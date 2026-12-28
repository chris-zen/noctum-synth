use noctum_core::{
    sequencer::{MAX_ROWS, ParamTarget, Pattern, PatternRow},
    voice::block_layout::VoicesVecF32,
};
use noctum_placement::audio_rate;

use crate::instrument::{
    ModSource, ModulationParam,
    patch::{
        AuxEnvelopeParams, DedicatedModSource, LFO_COUNT, LayerPatch, LfoParams,
        MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, ModMatrix, ModRoute,
    },
    units::SEQUENCED_PITCH_SEMITONES,
    voice::{
        VoiceDriver,
        param_mod::{ParamDestination, param_destination},
    },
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
    pub(crate) fn test_matrix_slot(&self, index: usize) -> crate::instrument::ModMatrixSlot {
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
    /// Grouped by [`RouteStage`].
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
        let routes = enabled_routes(matrix, pattern_routes);

        // An LFO, envelope 3 or a free slot does nothing at a zero amount,
        // unless something that works moves it. What starts to work this way can
        // move the next one, so look again until nothing is added.
        let mut active_lfos = 0u8;
        for (index, lfo) in lfos.iter().enumerate() {
            if lfo.depth != 0.0 {
                active_lfos |= 1 << index;
            }
        }
        let mut active_aux = aux.amount != 0.0;
        let mut moved_slots = 0u8;
        loop {
            let known = (active_lfos, active_aux, moved_slots);
            let (known_lfos, known_aux, known_slots) = known;
            let mut note_target = |target| match target {
                RouteTarget::LfoDepths(lfos) => active_lfos |= lfos,
                RouteTarget::AuxAmount => active_aux = true,
                RouteTarget::MatrixAmount(slot) => moved_slots |= 1 << slot,
                _ => {}
            };
            for (index, lfo) in lfos.iter().enumerate() {
                if known_lfos & (1 << index) != 0 {
                    note_target(RouteTarget::of(lfo.destination));
                }
            }
            if known_aux {
                note_target(RouteTarget::of(aux.destination));
            }
            for route in &routes {
                if route.can_work(known_slots) {
                    note_target(route.target);
                }
            }
            if (active_lfos, active_aux, moved_slots) == known {
                break;
            }
        }

        // The routes that work, in the order of the patch.
        let mut working = CompiledModRoutes::new();
        for (index, lfo) in lfos.iter().enumerate() {
            if lfo.destination != ModDestination::Off && active_lfos & (1 << index) != 0 {
                let source = CompiledModSource::Standard(LFO_SOURCES[index]);
                push_route(
                    &mut working,
                    CompiledModRoute {
                        osc_freq_pitch_scale: OscFreqPitchScale::Lfo,
                        ..CompiledModRoute::new(source, lfo.destination, 1.0)
                    },
                );
            }
        }
        if aux.destination != ModDestination::Off && active_aux {
            let source = CompiledModSource::AuxSignal;
            push_route(
                &mut working,
                CompiledModRoute::new(source, aux.destination, 1.0),
            );
        }
        for route in &routes {
            if route.can_work(moved_slots) {
                push_route(&mut working, *route);
            }
        }

        plan.active_lfo_mask = active_lfos;
        for route in &working {
            if let CompiledModSource::Standard(source) = route.source
                && let Some(index) = lfo_index(source)
            {
                plan.active_lfo_mask |= 1 << index;
            }
            match route.target {
                RouteTarget::LfoRates(lfos) => plan.rate_target_mask |= lfos,
                RouteTarget::LfoDepths(lfos) => plan.depth_target_mask |= lfos,
                _ => {}
            }
        }
        for stage in RouteStage::ALL {
            for route in &working {
                if route.target.stage() == stage {
                    push_route(&mut plan.routes, *route);
                }
            }
            plan.stage_ends[stage as usize] = plan.routes.len() as u8;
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
}

/// The routes of one kind of destination. Each stage sees what the ones before
/// it changed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RouteStage {
    /// The amounts of the free slots.
    MatrixAmounts,
    /// Envelope settings and oscillator slop.
    Params,
    /// The rates and depths of the LFOs.
    Lfos,
    /// Oscillators, filter, amplifier and effects.
    Voice,
    /// No destination. These never run, but they keep the LFOs running.
    Nothing,
}

impl RouteStage {
    const COUNT: usize = 5;
    const ALL: [Self; Self::COUNT] = [
        Self::MatrixAmounts,
        Self::Params,
        Self::Lfos,
        Self::Voice,
        Self::Nothing,
    ];
}

/// What a route moves, as far as the plan has to know.
#[derive(Clone, Copy)]
enum RouteTarget {
    Nothing,
    /// The amount of a free slot.
    MatrixAmount(u8),
    /// The amount of envelope 3, alone or with the other envelopes.
    AuxAmount,
    /// Any other parameter.
    Param,
    /// One bit per LFO.
    LfoRates(u8),
    /// One bit per LFO.
    LfoDepths(u8),
    Voice,
}

impl RouteTarget {
    fn of(destination: ModDestination) -> Self {
        match destination {
            ModDestination::Off => Self::Nothing,
            ModDestination::Lfo1Frequency => Self::LfoRates(1 << 0),
            ModDestination::Lfo2Frequency => Self::LfoRates(1 << 1),
            ModDestination::Lfo3Frequency => Self::LfoRates(1 << 2),
            ModDestination::Lfo4Frequency => Self::LfoRates(1 << 3),
            ModDestination::LfoAllFrequency => Self::LfoRates(0b1111),
            ModDestination::Lfo1Amount => Self::LfoDepths(1 << 0),
            ModDestination::Lfo2Amount => Self::LfoDepths(1 << 1),
            ModDestination::Lfo3Amount => Self::LfoDepths(1 << 2),
            ModDestination::Lfo4Amount => Self::LfoDepths(1 << 3),
            ModDestination::LfoAllAmount => Self::LfoDepths(0b1111),
            _ => match param_destination(destination) {
                Some(ParamDestination::MatrixAmount(slot)) => Self::MatrixAmount(slot),
                Some(ParamDestination::AuxEnvAmount | ParamDestination::EnvAllAmount) => {
                    Self::AuxAmount
                }
                Some(_) => Self::Param,
                None => Self::Voice,
            },
        }
    }

    fn stage(self) -> RouteStage {
        match self {
            Self::Nothing => RouteStage::Nothing,
            Self::MatrixAmount(_) => RouteStage::MatrixAmounts,
            Self::AuxAmount | Self::Param => RouteStage::Params,
            Self::LfoRates(_) | Self::LfoDepths(_) => RouteStage::Lfos,
            Self::Voice => RouteStage::Voice,
        }
    }
}

/// What the matrix and the pattern's rows switch on, also at a zero amount.
fn enabled_routes(matrix: &ModMatrix, pattern_routes: &PatternRoutes) -> CompiledModRoutes {
    let mut routes = CompiledModRoutes::new();
    for (index, slot) in matrix.free_slots.iter().enumerate() {
        if !slot.enabled {
            continue;
        }
        let source = match sequence_source(slot.source) {
            Some(row) => match pattern_routes.get(row) {
                Some(route) => CompiledModSource::PatternRow(route.row),
                // The pattern does not have the row.
                None => continue,
            },
            None => CompiledModSource::Standard(slot.source),
        };
        push_route(
            &mut routes,
            CompiledModRoute {
                matrix_slot: Some(index as u8),
                ..CompiledModRoute::new(source, slot.destination, slot.amount)
            },
        );
    }
    for (source, slot) in DedicatedModSource::ALL.iter().zip(&matrix.dedicated) {
        if slot.enabled {
            let source = CompiledModSource::Standard(source.source());
            push_route(
                &mut routes,
                CompiledModRoute::new(source, slot.destination, slot.amount),
            );
        }
    }
    for route in pattern_routes {
        if route.destination != ModDestination::Off {
            let source = CompiledModSource::PatternDirect(route.row);
            push_route(
                &mut routes,
                CompiledModRoute::new(source, route.destination, route.amount),
            );
        }
    }
    routes
}

fn push_route(routes: &mut CompiledModRoutes, route: CompiledModRoute) {
    let pushed = routes.push(route);
    debug_assert!(pushed.is_ok());
}

fn lfo_index(source: ModSource) -> Option<usize> {
    LFO_SOURCES.iter().position(|lfo| *lfo == source)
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
            Self::Lfo => crate::instrument::units::LFO_OSC_FREQ_SEMITONES_AT_FULL,
            Self::Matrix => crate::instrument::units::MATRIX_OSC_FREQ_SEMITONES_AT_FULL,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CompiledModRoute {
    source: CompiledModSource,
    destination: ModDestination,
    target: RouteTarget,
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
            target: RouteTarget::of(destination),
            amount,
            osc_freq_pitch_scale: OscFreqPitchScale::Matrix,
            matrix_slot: None,
        }
    }

    /// Whether its amount can be other than zero, if routes move the amounts of
    /// `moved_slots`.
    fn can_work(&self, moved_slots: u8) -> bool {
        let is_moved = |slot: u8| moved_slots & (1 << slot) != 0;
        self.amount != 0.0 || self.matrix_slot.is_some_and(is_moved)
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
                / crate::instrument::units::MATRIX_OSC_FREQ_SEMITONES_AT_FULL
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
    use crate::instrument::{LayerPatch, ModMatrixSlot};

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
