//! Per-lane note, gate, and lifecycle state for one SIMD voice block.
//!
//! A [`Lanes`] bank tracks which MIDI notes occupy each wide lane, queues
//! voice-steal replacements as [`PendingNote`]s, and applies short lifecycle
//! fades so biased VCA levels do not click when a lane is stolen or restarted.

use crate::{
    dsp::{DEFAULT_PARAMETER_SMOOTHING_SECONDS, parameter_smoother::WideParameterSmoother},
    voice::block_layout::{
        BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32, voice_pan_position,
    },
};

/// Sample-accurate gain ramp used by lifecycle fade-in and fade-out.
#[derive(Clone, Copy, Default)]
struct LaneFade {
    start: f32,
    target: f32,
    remaining: u32,
    total: u32,
}

/// Optional pitch glide applied when a lane starts or retunes.
#[derive(Clone, Copy, Default)]
pub struct NoteGlide {
    /// Absolute MIDI note to glide from; `None` uses the lane's current pitch.
    pub start_note: Option<u8>,
    /// When false, the oscillator jumps to the target without ramping.
    pub enabled: bool,
}

/// Note waiting to start after the current lane finishes a voice-steal shutdown.
#[derive(Clone, Copy)]
pub struct PendingNote {
    /// MIDI note number to trigger once the lane is silent.
    pub note: u8,
    /// Note-on velocity in `0.0..=1.0`.
    pub velocity: f32,
    /// Whether key-synced LFOs should reset when this note starts.
    pub reset_key_synced_lfos: bool,
    /// Optional glide into the pending pitch.
    pub glide: NoteGlide,
}

/// Mutable state for one physical voice lane inside a wide block.
#[derive(Clone, Copy)]
struct Lane {
    note: u8,
    velocity: f32,
    gate: bool,
    age: u64,
    pending: Option<PendingNote>,
    tuning_cents: f32,
    pan_position: f32,
    lifecycle_gain: f32,
    lifecycle_fade: LaneFade,
}

impl Default for Lane {
    fn default() -> Self {
        Self {
            note: 60,
            velocity: 1.0,
            gate: false,
            age: 0,
            pending: None,
            tuning_cents: 0.0,
            pan_position: 0.0,
            lifecycle_gain: 0.0,
            lifecycle_fade: LaneFade::default(),
        }
    }
}

/// SIMD-width bank of note/gate/lifecycle lanes for one voice block.
///
/// Velocity is smoothed across control ticks. Lifecycle gain is a separate
/// multiplier used when a biased VCA would otherwise make a stolen or restarted
/// lane audible immediately.
pub struct Lanes {
    lanes: VoicesArrayOf<Lane>,
    velocity: WideParameterSmoother<BLOCK_REGISTERS>,
    pending_mask: u8,
}

impl Lanes {
    /// Creates a lane bank with default notes and deterministic pan positions.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            lanes: core::array::from_fn(|lane| Lane {
                pan_position: voice_pan_position(lane, VOICES_PER_BLOCK),
                ..Lane::default()
            }),
            velocity: WideParameterSmoother::new(
                1.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            pending_mask: 0,
        }
    }

    /// Updates velocity smoothing to the current control-rate sample rate.
    pub fn set_control_rate(&mut self, control_rate: f32) {
        self.velocity.set_sample_rate(control_rate);
    }

    /// Returns the current smoothed velocity for every lane.
    pub fn velocities(&self) -> VoicesVecF32 {
        self.velocity.value()
    }

    /// Advances velocity smoothing one control tick toward each lane's target.
    pub fn smooth_velocities(&mut self) {
        for (lane, lane_state) in self.lanes.iter().enumerate() {
            self.velocity.set_target_lane(lane, lane_state.velocity);
        }
        self.velocity.render_audio();
    }

    /// Returns each lane's MIDI note number as a wide float vector.
    pub fn notes_as_f32(&self) -> VoicesVecF32 {
        VoicesVecF32::from_array(self.lanes.map(|lane| lane.note as f32))
    }

    /// Returns each lane's stereo pan coefficient in `-1.0..=1.0`.
    pub fn pan_positions(&self) -> VoicesVecF32 {
        VoicesVecF32::from_array(self.lanes.map(|lane| lane.pan_position))
    }

    /// Returns MIDI note plus fine tuning in semitones for every lane.
    pub fn note_semitones(&self) -> VoicesArrayOf<f32> {
        core::array::from_fn(|lane| {
            f32::from(self.lanes[lane].note) + self.lanes[lane].tuning_cents / 100.0
        })
    }

    /// Returns the per-lane fine-tuning offsets in cents.
    pub fn tuning_cents_array(&self) -> VoicesArrayOf<f32> {
        self.lanes.map(|lane| lane.tuning_cents)
    }

    /// Replaces every lane's fine-tuning offset in cents.
    pub fn set_tuning_cents_array(&mut self, tuning_cents: VoicesArrayOf<f32>) {
        for (lane, cents) in self.lanes.iter_mut().zip(tuning_cents) {
            lane.tuning_cents = cents;
        }
    }

    /// Sets stereo pan coefficients, clamping each value to `-1.0..=1.0`.
    pub fn set_pan_positions(&mut self, positions: VoicesArrayOf<f32>) {
        for (lane, position) in self.lanes.iter_mut().zip(positions) {
            lane.pan_position = position.clamp(-1.0, 1.0);
        }
    }

    /// Returns whether the lane gate is currently open.
    pub fn gate(&self, lane: usize) -> bool {
        self.lanes[lane].gate
    }

    /// Returns how many control ticks the lane has been gated.
    pub fn age(&self, lane: usize) -> u64 {
        self.lanes[lane].age
    }

    /// Returns the current lifecycle gain for every lane.
    pub fn lifecycle_gains_array(&self) -> VoicesArrayOf<f32> {
        self.lanes.map(|lane| lane.lifecycle_gain)
    }

    /// Returns whether a voice-steal replacement is queued on the lane.
    pub fn has_pending(&self, lane: usize) -> bool {
        self.lanes[lane].pending.is_some()
    }

    /// Returns the queued replacement note, if any.
    pub fn pending(&self, lane: usize) -> Option<PendingNote> {
        self.lanes[lane].pending
    }

    /// Bitmask of lanes that currently hold a [`PendingNote`].
    pub fn pending_mask(&self) -> u8 {
        self.pending_mask
    }

    /// Queues a replacement note and stores its fine tuning for the steal path.
    pub fn set_pending(&mut self, lane: usize, pending: PendingNote, tuning_cents: f32) {
        self.lanes[lane].pending = Some(pending);
        self.lanes[lane].tuning_cents = tuning_cents;
        self.pending_mask |= 1 << lane;
    }

    /// Drops any queued replacement without starting it.
    pub fn clear_pending(&mut self, lane: usize) {
        self.lanes[lane].pending = None;
        self.pending_mask &= !(1 << lane);
    }

    /// Clears every queued replacement note.
    pub fn clear_all_pending(&mut self) {
        for lane in &mut self.lanes {
            lane.pending = None;
        }
        self.pending_mask = 0;
    }

    /// Removes and returns the queued replacement, leaving the mask bit set until
    /// the caller clears it via [`Self::clear_pending`] or a later note-on.
    pub fn take_pending(&mut self, lane: usize) -> Option<PendingNote> {
        self.lanes[lane].pending.take()
    }

    /// Opens the gate for a new note, clearing any pending replacement.
    ///
    /// Velocity snaps immediately when the lane was previously ungated; otherwise
    /// it smooths toward the new value.
    pub fn begin_note_on(&mut self, lane: usize, note: u8, velocity: f32, tuning_cents: f32) {
        let snap_velocity = !self.lanes[lane].gate;
        self.lanes[lane].pending = None;
        self.pending_mask &= !(1 << lane);
        self.lanes[lane].note = note;
        self.lanes[lane].velocity = velocity;
        if snap_velocity {
            self.velocity.snap_lane(lane, velocity);
        } else {
            self.velocity.set_target_lane(lane, velocity);
        }
        self.lanes[lane].gate = true;
        self.lanes[lane].age = 0;
        self.lanes[lane].tuning_cents = tuning_cents;
    }

    /// Updates pitch and velocity on a sounding lane without changing gate state.
    pub fn update_sounding_lane(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        tuning_cents: f32,
    ) {
        self.lanes[lane].note = note;
        self.lanes[lane].velocity = velocity;
        self.lanes[lane].tuning_cents = tuning_cents;
        self.velocity.set_target_lane(lane, velocity);
    }

    /// Rewrites a queued replacement in place.
    ///
    /// Returns `false` when the lane has no pending note.
    pub fn update_pending_lane(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        tuning_cents: f32,
        should_glide: bool,
    ) -> bool {
        let Some(pending) = &mut self.lanes[lane].pending else {
            return false;
        };
        pending.note = note;
        pending.velocity = velocity;
        pending.glide.enabled = should_glide;
        self.lanes[lane].tuning_cents = tuning_cents;
        true
    }

    /// Closes the gate without touching envelopes or lifecycle gain.
    pub fn release_gate(&mut self, lane: usize) {
        self.lanes[lane].gate = false;
    }

    /// Closes every lane gate.
    pub fn release_all_gates(&mut self) {
        for lane in &mut self.lanes {
            lane.gate = false;
        }
    }

    /// Advances age counters for gated lanes by one control tick.
    pub fn advance_ages(&mut self) {
        for lane in &mut self.lanes {
            if lane.gate {
                lane.age += 1;
            }
        }
    }

    /// Note currently claimed by the lane: pending first, else the gated note.
    pub fn active_note(&self, lane: usize) -> Option<u8> {
        self.lanes[lane]
            .pending
            .map(|pending| pending.note)
            .or_else(|| self.lanes[lane].gate.then_some(self.lanes[lane].note))
    }

    /// Invokes `f` for each lane's active MIDI note.
    pub fn for_each_active_note(&self, mut f: impl FnMut(u8)) {
        for lane in &self.lanes {
            if let Some(pending) = lane.pending {
                f(pending.note);
            } else if lane.gate {
                f(lane.note);
            }
        }
    }

    /// Returns the current lifecycle gain for one lane.
    pub fn lifecycle_gain(&self, lane: usize) -> f32 {
        self.lanes[lane].lifecycle_gain
    }

    /// Samples remaining in the lane's lifecycle fade, or zero when idle.
    pub fn lifecycle_fade_remaining(&self, lane: usize) -> u32 {
        self.lanes[lane].lifecycle_fade.remaining
    }

    /// Brings lifecycle gain to unity, fading in when a biased VCA needs it.
    pub fn activate_lifecycle_lane(
        &mut self,
        lane: usize,
        vca_initial_level: f32,
        shutdown_samples: u32,
    ) {
        if vca_initial_level > 0.0 && self.lanes[lane].lifecycle_gain < 1.0 {
            self.start_lifecycle_fade(lane, 1.0, shutdown_samples);
        } else {
            self.set_lifecycle_gain(lane, 1.0);
        }
    }

    /// Starts a smooth lifecycle fade-out used before a voice-steal restart.
    pub fn fade_out_lifecycle_lane(&mut self, lane: usize, shutdown_samples: u32) {
        self.start_lifecycle_fade(lane, 0.0, shutdown_samples);
    }

    /// Advances every lifecycle fade by one sample and returns the wide gain vector.
    pub fn next_lifecycle_gain(&mut self) -> VoicesVecF32 {
        let mut gains = self.lifecycle_gains_array();
        for (lane, gain) in gains.iter_mut().enumerate() {
            let fade = &mut self.lanes[lane].lifecycle_fade;
            let remaining = fade.remaining;
            if remaining == 0 {
                continue;
            }
            let next_remaining = remaining - 1;
            fade.remaining = next_remaining;
            if next_remaining == 0 {
                *gain = fade.target;
                self.lanes[lane].lifecycle_gain = fade.target;
                continue;
            }
            let progress = 1.0 - next_remaining as f32 / fade.total as f32;
            let smooth = progress * progress * (3.0 - 2.0 * progress);
            let start = fade.start;
            *gain = start + (fade.target - start) * smooth;
            self.lanes[lane].lifecycle_gain = *gain;
        }
        VoicesVecF32::from_array(gains)
    }

    fn start_lifecycle_fade(&mut self, lane: usize, target: f32, shutdown_samples: u32) {
        let current = self.lanes[lane].lifecycle_gain;
        if current == target {
            self.set_lifecycle_gain(lane, target);
            return;
        }
        let samples = shutdown_samples.max(1);
        let fade = &mut self.lanes[lane].lifecycle_fade;
        fade.start = current;
        fade.target = target;
        fade.remaining = samples;
        fade.total = samples;
    }

    fn set_lifecycle_gain(&mut self, lane: usize, gain: f32) {
        self.lanes[lane].lifecycle_gain = gain;
        let fade = &mut self.lanes[lane].lifecycle_fade;
        fade.start = gain;
        fade.target = gain;
        fade.remaining = 0;
        fade.total = 0;
    }
}

impl Lanes {
    /// Pan position of every voice.
    pub fn pan_positions_array(&self) -> VoicesArrayOf<f32> {
        self.lanes.map(|lane| lane.pan_position)
    }

    /// Gate of every voice.
    pub fn gates_array(&self) -> VoicesArrayOf<bool> {
        self.lanes.map(|lane| lane.gate)
    }

    /// MIDI note of every voice.
    pub fn notes_array(&self) -> VoicesArrayOf<u8> {
        self.lanes.map(|lane| lane.note)
    }

    /// MIDI note of one voice.
    pub fn note(&self, lane: usize) -> u8 {
        self.lanes[lane].note
    }
}
