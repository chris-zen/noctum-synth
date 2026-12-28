//! What the MIDI side tells the audio task, in order.
//!
//! One queue takes notes, controllers, clock and program changes alike, so that
//! each acts on what came before it. The MIDI side is to wait for
//! [`EventQueue::free`] room before it sends, and then nothing is lost. If it
//! gives up waiting, since the audio stands still, and an event is lost whose
//! loss would leave a note or a wheel stuck, the queue delivers
//! [`Event::LetGo`] in its place.

use core::cell::RefCell;

use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use heapless::Deque;

use noctum_core::ControlMessage;

use crate::selkie::program::Program;

pub const QUEUE_CAPACITY: usize = 64;

/// One thing for the audio task to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Control(ControlMessage),
    /// Play this program, if there is one.
    Program(Program),
    /// Store the sound, as all events before this one have made it, in this
    /// user slot.
    Save(u8),
    /// Replace the sound with the init patch.
    Init,
    /// Release every key and bring pedal, wheels and pressure to rest.
    LetGo,
}

impl Event {
    /// Whether `next`, coming right after this event or after others that this
    /// is true of, leaves nothing of it to hear.
    fn is_replaced_by(&self, next: &Self) -> bool {
        use ControlMessage::{ModWheel, PitchBend, Pressure, SetGlobalParam, SetParam};
        let (Self::Control(queued), Self::Control(next)) = (self, next) else {
            return false;
        };
        match (queued, next) {
            (PitchBend { .. }, PitchBend { .. })
            | (ModWheel { .. }, ModWheel { .. })
            | (Pressure { .. }, Pressure { .. }) => true,
            (SetParam { param: queued, .. }, SetParam { param: next, .. }) => queued == next,
            (SetGlobalParam { param: queued, .. }, SetGlobalParam { param: next, .. }) => {
                queued == next
            }
            _ => false,
        }
    }

    /// Whether this is a position of a knob or a wheel, which may take the
    /// place of an older one of the same.
    fn is_position(&self) -> bool {
        self.is_replaced_by(self)
    }

    /// Whether something would stay on for good without this event.
    fn ends_something(&self) -> bool {
        use ControlMessage::{
            AllNotesOff, ControlChange, ModWheel, NoteOff, PitchBend, Pressure, SustainPedal,
        };
        match self {
            Self::LetGo => true,
            Self::Program(_) | Self::Save(_) | Self::Init => false,
            Self::Control(message) => matches!(
                message,
                NoteOff { .. }
                    | AllNotesOff
                    // All Sound Off.
                    | ControlChange { .. }
                    | SustainPedal { .. }
                    | PitchBend { .. }
                    | ModWheel { .. }
                    | Pressure { .. }
            ),
        }
    }
}

struct Inner {
    queue: Deque<Event, QUEUE_CAPACITY>,
    /// How many events are to be received before the [`Event::LetGo`] that
    /// stands for lost ones.
    let_go_after: Option<usize>,
}

/// From one or more senders to one receiver, none of which ever waits here.
pub struct EventQueue {
    inner: Mutex<CriticalSectionRawMutex, RefCell<Inner>>,
}

impl Default for EventQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl EventQueue {
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(RefCell::new(Inner {
                queue: Deque::new(),
                let_go_after: None,
            })),
        }
    }

    /// Queues `event`. A position of a wheel or a knob replaces an older one,
    /// unless something else came between them, such as a note that was to
    /// sound with the older one. Returns whether it will be received.
    pub fn send(&self, event: Event) -> bool {
        self.inner.lock(|inner| {
            let mut inner = inner.borrow_mut();
            if event.is_position() {
                let older = inner
                    .queue
                    .iter_mut()
                    .rev()
                    .take_while(|queued| queued.is_position())
                    .find(|queued| queued.is_replaced_by(&event));
                if let Some(older) = older {
                    *older = event;
                    return true;
                }
            }
            let is_queued = inner.queue.push_back(event).is_ok();
            if !is_queued && event.ends_something() {
                inner.let_go_after = Some(inner.queue.len());
            }
            is_queued
        })
    }

    pub fn try_receive(&self) -> Option<Event> {
        self.inner.lock(|inner| {
            let mut inner = inner.borrow_mut();
            if inner.let_go_after == Some(0) {
                inner.let_go_after = None;
                return Some(Event::LetGo);
            }
            let event = inner.queue.pop_front()?;
            if let Some(remaining) = &mut inner.let_go_after {
                *remaining -= 1;
            }
            Some(event)
        })
    }

    /// Whether the next event to be received changes the whole sound.
    pub fn is_program_next(&self) -> bool {
        self.inner.lock(|inner| {
            let inner = inner.borrow();
            inner.let_go_after != Some(0)
                && matches!(inner.queue.front(), Some(Event::Program(_) | Event::Init))
        })
    }

    /// Events that can be sent for sure.
    pub fn free(&self) -> usize {
        self.inner
            .lock(|inner| QUEUE_CAPACITY - inner.borrow().queue.len())
    }
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use noctum_core::control::LayerTarget;
    use noctum_selkie::{ParamId, midi::ALL_SOUND_OFF};

    use super::*;

    const ON: Event = note_on(60);
    const OFF: Event = Event::Control(ControlMessage::NoteOff { note: 60 });

    #[test]
    fn events_come_out_in_order() {
        let queue = EventQueue::new();
        let events = [
            Event::Program(Program::User(3)),
            ON,
            bend(0.5),
            Event::Save(4),
            OFF,
            Event::LetGo,
        ];
        for event in events {
            assert!(queue.send(event));
        }
        assert_eq!(drain(&queue), events);
    }

    #[test]
    fn a_stream_of_positions_takes_one_place_each() {
        let queue = EventQueue::new();
        for step in 0..1_000 {
            let value = step as f32 / 1_000.0;
            queue.send(bend(value));
            queue.send(knob(ParamId::ExciterColour, value));
            queue.send(knob(ParamId::ResonatorDamping, value));
        }
        assert_eq!(
            drain(&queue),
            [
                bend(0.999),
                knob(ParamId::ExciterColour, 0.999),
                knob(ParamId::ResonatorDamping, 0.999)
            ]
        );
    }

    #[test]
    fn a_position_does_not_pass_a_note() {
        let queue = EventQueue::new();
        let events = [bend(0.5), ON, bend(0.0)];
        for event in events {
            queue.send(event);
        }
        assert_eq!(drain(&queue), events);
    }

    #[test]
    fn a_panic_after_a_note_is_not_merged_into_one_before_it() {
        for panic in [
            Event::Control(ControlMessage::AllNotesOff),
            Event::Control(ControlMessage::ControlChange {
                controller: ALL_SOUND_OFF,
                value: 0.0,
            }),
        ] {
            let queue = EventQueue::new();
            let events = [panic, ON, panic];
            for event in events {
                queue.send(event);
            }
            assert_eq!(drain(&queue), events);
        }
    }

    #[test]
    fn a_lost_release_lets_go_of_all_at_its_place() {
        let queue = EventQueue::new();
        for _ in 0..QUEUE_CAPACITY {
            queue.send(ON);
        }
        assert_eq!(queue.free(), 0);
        queue.send(OFF);
        // Room again, and the player strikes once more: that note stays.
        assert_eq!(queue.try_receive(), Some(ON));
        queue.send(note_on(62));

        let events = drain(&queue);
        assert_eq!(events.len(), QUEUE_CAPACITY + 1);
        assert_eq!(events[QUEUE_CAPACITY - 1..], [Event::LetGo, note_on(62)]);
        assert_eq!(queue.try_receive(), None);
    }

    #[test]
    fn a_later_loss_moves_the_letting_go_to_its_own_place() {
        let queue = EventQueue::new();
        for _ in 0..QUEUE_CAPACITY {
            queue.send(ON);
        }
        queue.send(OFF);
        assert_eq!(queue.try_receive(), Some(ON));
        queue.send(ON);
        queue.send(OFF);

        let events = drain(&queue);
        assert_eq!(events.last(), Some(&Event::LetGo));
        assert_eq!(events.len(), QUEUE_CAPACITY + 1);
    }

    #[test]
    fn losing_a_note_or_a_knob_changes_nothing_else() {
        let queue = EventQueue::new();
        for _ in 0..QUEUE_CAPACITY {
            queue.send(ON);
        }
        assert!(!queue.send(ON));
        queue.send(knob(ParamId::ResonatorLevel, 0.5));
        assert_eq!(drain(&queue), [ON; QUEUE_CAPACITY]);
    }

    const fn note_on(note: u8) -> Event {
        Event::Control(ControlMessage::NoteOn {
            note,
            velocity: 1.0,
        })
    }

    fn bend(value: f32) -> Event {
        Event::Control(ControlMessage::PitchBend { value })
    }

    fn knob(id: ParamId, value: f32) -> Event {
        Event::Control(ControlMessage::SetParam {
            target: LayerTarget::Edit,
            param: id.into(),
            value,
        })
    }

    fn drain(queue: &EventQueue) -> Vec<Event> {
        core::iter::from_fn(|| queue.try_receive()).collect()
    }
}
