//! The layer's sequencers, one frame at a time: what they do at a frame, and
//! that applied to the voice pool. Both renders use them: the per-sample render
//! applies a frame's events at once, the phases plan a period ahead and apply
//! each event when the voices reach its frame.
//!
//! [`LayerEngine::plan_frame`] takes no pool: the borrow checker is the proof
//! that the three sequencer state machines (`poly`, `gated`, `arp`) read no
//! voice state. Their inputs are their own state, the held keys and the
//! patch, which only control messages change, and those are applied between
//! periods. Applying an event ([`LayerEngine::apply_planned_event`]) changes
//! only the pool and which voices the `player` uses, never the held keys or
//! the sequencers, so the plan for a frame does not depend on the events applied
//! before it.

use synth_core::{arp::ArpEvent, voice::NoteGlide};

use crate::rev2::{
    layer::{LayerEngine, VoicePool},
    sequencer::{gated::GatedEvent, poly::PolyEvent},
};

/// The most events one layer raises in a frame: only one of the polyphonic
/// sequencer, the gated sequencer and the arpeggiator raises them at a time.
pub(crate) const EVENTS_PER_FRAME: usize = 1;

/// What a layer's sequencers do at one frame. The plan records it; the
/// conductor applies it to the pool at that frame.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LayerEvent {
    Poly(PolyEvent),
    /// A gated-sequencer gate that drives the envelopes (envelope gating was
    /// on at that frame).
    Gated(GatedEvent),
    /// The arpeggiator releases `previous` and, with `next`, plays a note
    /// with that velocity.
    Arp {
        previous: Option<u8>,
        next: Option<(u8, f32)>,
    },
}

impl<const PACKS: usize> LayerEngine<PACKS> {
    /// Advances the sequencers by one frame, as the per-sample render does
    /// before its voices, and reports the events of that frame. Updates
    /// `performance.sequence`, the gated outputs the voices read this frame.
    pub(crate) fn plan_frame(&mut self, mut emit: impl FnMut(LayerEvent)) {
        if self.poly.is_active() {
            if let Some(event) = self.poly.advance() {
                emit(LayerEvent::Poly(event));
            }
            return;
        }
        let arpeggiated = self.arp.params().enabled;
        let held_note = if arpeggiated {
            self.arp.current_note().is_some()
        } else {
            !self.player.keys().is_empty()
        };
        if self.gated.is_active(held_note) {
            if let Some(event) = self.gated.advance(held_note)
                && self.gated.envelope_gating()
            {
                emit(LayerEvent::Gated(event));
            }
            self.performance.sequence = self.gated.outputs();
        }
        if !arpeggiated {
            return;
        }
        let previous = self.arp.current_note();
        match self.arp.advance(1) {
            Some(ArpEvent::Release(_)) if previous.is_some() => {
                self.gated.note_off_all();
                emit(LayerEvent::Arp {
                    previous,
                    next: None,
                });
            }
            Some(ArpEvent::Step(note)) => {
                let rest = self.step_gated_with_arp();
                emit(LayerEvent::Arp {
                    previous,
                    next: (!rest).then_some((note, self.arp.current_velocity())),
                });
            }
            _ => {}
        }
    }

    /// Plays the next gated step for an arpeggiator note, in Key Step only, and
    /// returns whether the step is a rest that silences the note.
    fn step_gated_with_arp(&mut self) -> bool {
        let Some(event) = self.gated.note_on(false) else {
            return false;
        };
        self.performance.sequence = self.gated.outputs();
        event == GatedEvent::Boundary { gate: false } && self.gated.envelope_gating()
    }

    /// Applies a planned event, as the per-sample render does at its frame.
    // Rare, so kept out of the per-sample code and its fast memory.
    #[inline(never)]
    pub(crate) fn apply_planned_event(&mut self, pool: &mut VoicePool<PACKS>, event: LayerEvent) {
        match event {
            LayerEvent::Poly(PolyEvent::Step(step)) => self.apply_poly_step(pool, step),
            LayerEvent::Poly(PolyEvent::GateOff(release)) => {
                self.player.stop_sequence(pool, release);
            }
            LayerEvent::Gated(GatedEvent::Boundary { gate: true }) => {
                self.rebuild_sounding_notes(pool);
            }
            LayerEvent::Gated(GatedEvent::Boundary { gate: false } | GatedEvent::GateOff) => {
                self.player.release_held_keys(pool);
            }
            LayerEvent::Arp { previous, next } => {
                if let Some(previous) = previous {
                    self.player.stop_note(pool, previous);
                }
                if let Some((note, velocity)) = next {
                    let glide = NoteGlide {
                        start_note: previous.filter(|_| self.glide_enabled),
                        enabled: self.glide_enabled,
                    };
                    self.player.play_note(pool, note, velocity, glide, true);
                }
            }
        }
    }

    /// Advances the sequencers by one frame and applies their events at once:
    /// the per-sample render's step before its voices.
    #[cfg(any(test, not(feature = "render-phases")))]
    #[inline(always)]
    pub(crate) fn advance_sequencers(&mut self, pool: &mut VoicePool<PACKS>) {
        let mut events = [None; EVENTS_PER_FRAME];
        let mut count = 0;
        self.plan_frame(|event| {
            events[count] = Some(event);
            count += 1;
        });
        // Most frames have no event.
        if count == 0 {
            return;
        }
        for event in events.into_iter().flatten() {
            self.apply_planned_event(pool, event);
        }
    }
}
