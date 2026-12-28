//! The layer's pattern and arpeggiator, one frame at a time: what they do at a frame, and
//! that applied to the voice pool. Both renders use them: the per-sample render
//! applies a frame's events at once, the phases plan a period ahead and apply
//! each event when the voices reach its frame.
//!
//! [`LayerEngine::plan_frame`] takes no pool: the borrow checker is the proof
//! that the sequencer state machines (`pattern`, `arp`) read
//! no voice state. Their inputs are their own state, the held keys and the
//! patch, which only control messages change, and those are applied between
//! periods. Applying an event ([`LayerEngine::apply_planned_event`]) changes
//! only the pool and which voices the `player` uses, never the held keys or
//! the sequencers, so the plan for a frame does not depend on the events applied
//! before it.

use noctum_core::{
    arp::ArpEvent,
    sequencer::{PatternBank, PatternEvent},
    voice::NoteGlide,
};

use crate::instrument::layer::{LayerEngine, VoicePool};

/// The most events one layer raises in a frame: the arpeggiator can play a note
/// that steps the pattern.
pub(crate) const EVENTS_PER_FRAME: usize = 2;

/// What a layer's sequencers do at one frame. The plan records it; the
/// conductor applies it to the pool at that frame.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LayerEvent {
    Pattern(PatternEvent),
    /// The arpeggiator releases `previous` and, with `next`, plays a note
    /// with that velocity.
    Arp {
        previous: Option<u8>,
        next: Option<(u8, f32)>,
    },
}

impl<const PACKS: usize> LayerEngine<PACKS> {
    /// Advances the sequencers by one frame, as the per-sample render does
    /// before its voices, and reports the events of that frame.
    ///
    /// `patterns` finds the layer's patterns. It is called only while one runs.
    /// Before it, the caller switches the pattern if that is due.
    pub(crate) fn plan_frame<'a>(
        &mut self,
        patterns: impl FnOnce() -> Option<&'a PatternBank>,
        mut emit: impl FnMut(LayerEvent),
    ) {
        let arpeggiated = self.arp.params().enabled;
        let steps_pattern = arpeggiated && self.pattern.steps_with_keys();
        if steps_pattern {
            self.step_pattern_with_arp(&mut emit);
        }
        if self.pattern.is_running()
            && let Some(bank) = patterns()
        {
            if let Some(event) = self.pattern.advance(bank) {
                emit(LayerEvent::Pattern(event));
            }
            if self.pattern.is_in_use() {
                return;
            }
        }
        if !arpeggiated || steps_pattern {
            return;
        }
        let previous = self.arp.current_note();
        let next = match self.arp.advance(1) {
            Some(ArpEvent::Release(_)) if previous.is_some() => None,
            Some(ArpEvent::Step(note)) => Some((note, self.arp.current_velocity())),
            _ => return,
        };
        emit(LayerEvent::Arp { previous, next });
    }

    /// Advances the arpeggiator. Each of its notes counts as a key press for the
    /// pattern.
    fn step_pattern_with_arp(&mut self, emit: &mut impl FnMut(LayerEvent)) {
        let previous = self.arp.current_note();
        match self.arp.advance(1) {
            Some(ArpEvent::Release(_)) if previous.is_some() => {
                let _ = self.pattern.set_keys_held(false);
                emit(LayerEvent::Arp {
                    previous,
                    next: None,
                });
            }
            Some(ArpEvent::Step(note)) => {
                let _ = self.pattern.press_key(note);
                emit(LayerEvent::Arp {
                    previous,
                    next: Some((note, self.arp.current_velocity())),
                });
            }
            _ => {}
        }
    }

    /// Applies a planned event, as the per-sample render does at its frame.
    // Rare, so kept out of the per-sample code and its fast memory.
    #[inline(never)]
    pub(crate) fn apply_planned_event(&mut self, pool: &mut VoicePool<PACKS>, event: LayerEvent) {
        match event {
            LayerEvent::Pattern(event) => self.apply_pattern_event(pool, event),
            LayerEvent::Arp { previous, next } if self.player.gates_keys() => {
                let glide = NoteGlide {
                    start_note: previous.filter(|_| self.glide_enabled),
                    enabled: self.glide_enabled,
                };
                self.player.set_gated_arpeggio_note(pool, next, glide);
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
    pub(crate) fn advance_sequencers<'a>(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        patterns: impl FnOnce() -> Option<&'a PatternBank>,
    ) {
        let mut events = [None; EVENTS_PER_FRAME];
        let mut count = 0;
        self.plan_frame(patterns, |event| {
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
