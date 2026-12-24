//! Ordered performance events (notes, pedals, controllers, clock) for the audio task.
//!
//! The queue keeps MIDI order. When it is full, the events whose loss would leave
//! the instrument in a wrong state (note releases, All Notes Off, the sustain
//! pedal) are not dropped: each records the queue position it arrived at and is
//! delivered when the consumer reaches that position, so it can never overtake a
//! note-on that was queued before it. Continuous controllers keep one queued
//! value per controller, so a bend or pressure stream cannot crowd out notes.

use core::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::{TryReceiveError, TrySendError};
use heapless::Deque;

use synth_prophet::rev2::{ControlMessage, Rev2Message};

pub const PERFORMANCE_QUEUE_CAPACITY: usize = 32;

/// How an accepted event was stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Queued, or merged into a queued value of the same controller.
    Queued,
    /// The queue was full; the event waits outside it at its arrival position.
    Deferred,
}

struct Inner {
    queue: Deque<Rev2Message, PERFORMANCE_QUEUE_CAPACITY>,
    /// Events ever pushed / popped (wrapping): the arrival position of a
    /// deferred event is `pushed` at the moment it overflowed.
    pushed: u32,
    popped: u32,
    release_pending: [u32; 4],
    release_due: [u32; 128],
    all_notes_off_due: Option<u32>,
    sustain: Option<(bool, u32)>,
}

impl Inner {
    const fn new() -> Self {
        Self {
            queue: Deque::new(),
            pushed: 0,
            popped: 0,
            release_pending: [0; 4],
            release_due: [0; 128],
            all_notes_off_due: None,
            sustain: None,
        }
    }

    fn is_due(&self, position: u32) -> bool {
        self.popped.wrapping_sub(position) as i32 >= 0
    }

    /// Merges `command` into a queued event, or hands it back.
    fn merge(&mut self, command: Rev2Message) -> Result<(), Rev2Message> {
        let Rev2Message::Control(incoming) = command else {
            return Err(command);
        };
        let same = self.queue.iter_mut().find(|queued| {
            matches!(queued, Rev2Message::Control(queued) if merges_into(queued, &incoming))
        });
        match same {
            Some(queued) => {
                *queued = command;
                Ok(())
            }
            None => Err(command),
        }
    }

    fn defer(&mut self, command: &Rev2Message) -> bool {
        let Rev2Message::Control(command) = command else {
            return false;
        };
        let position = self.pushed;
        match *command {
            ControlMessage::NoteOff { note } | ControlMessage::NoteOn { note, .. }
                if is_release(command) && note < 128 =>
            {
                self.release_pending[usize::from(note / 32)] |= 1 << (note % 32);
                self.release_due[usize::from(note)] = position;
                true
            }
            ControlMessage::AllNotesOff => {
                // Every deferred release is due no later than this one.
                self.release_pending = [0; 4];
                self.all_notes_off_due = Some(position);
                true
            }
            ControlMessage::SustainPedal { pressed } => {
                self.sustain = Some((pressed, position));
                true
            }
            _ => false,
        }
    }

    fn take_due_deferred(&mut self) -> Option<ControlMessage> {
        if let Some(position) = self.all_notes_off_due
            && self.is_due(position)
        {
            self.all_notes_off_due = None;
            return Some(ControlMessage::AllNotesOff);
        }
        for word_index in 0..self.release_pending.len() {
            let mut word = self.release_pending[word_index];
            while word != 0 {
                let bit = word.trailing_zeros();
                word &= word - 1;
                let note = word_index as u8 * 32 + bit as u8;
                if self.is_due(self.release_due[usize::from(note)]) {
                    self.release_pending[word_index] &= !(1 << bit);
                    return Some(ControlMessage::NoteOff { note });
                }
            }
        }
        if let Some((pressed, position)) = self.sustain
            && self.is_due(position)
        {
            self.sustain = None;
            return Some(ControlMessage::SustainPedal { pressed });
        }
        None
    }
}

pub struct PerformanceQueue {
    inner: Mutex<CriticalSectionRawMutex, RefCell<Inner>>,
}

impl Default for PerformanceQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl PerformanceQueue {
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(RefCell::new(Inner::new())),
        }
    }

    pub fn try_send(
        &self,
        command: impl Into<Rev2Message>,
    ) -> Result<Admission, TrySendError<Rev2Message>> {
        let command = command.into();
        self.inner.lock(|inner| {
            let mut inner = inner.borrow_mut();
            let command = match inner.merge(command) {
                Ok(()) => return Ok(Admission::Queued),
                Err(command) => command,
            };
            match inner.queue.push_back(command) {
                Ok(()) => {
                    inner.pushed = inner.pushed.wrapping_add(1);
                    Ok(Admission::Queued)
                }
                Err(command) if inner.defer(&command) => Ok(Admission::Deferred),
                Err(command) => Err(TrySendError::Full(command)),
            }
        })
    }

    pub fn try_receive(&self) -> Result<Rev2Message, TryReceiveError> {
        self.inner.lock(|inner| {
            let mut inner = inner.borrow_mut();
            if let Some(command) = inner.take_due_deferred() {
                return Ok(command.into());
            }
            let command = inner.queue.pop_front().ok_or(TryReceiveError::Empty)?;
            inner.popped = inner.popped.wrapping_add(1);
            Ok(command)
        })
    }

    /// Free queue slots, for producers that wait instead of overflowing.
    pub fn free(&self) -> usize {
        self.inner
            .lock(|inner| PERFORMANCE_QUEUE_CAPACITY - inner.borrow().queue.len())
    }
}

fn is_release(command: &ControlMessage) -> bool {
    match command {
        ControlMessage::NoteOff { .. } => true,
        ControlMessage::NoteOn { velocity, .. } => *velocity <= 0.0,
        _ => false,
    }
}

/// Whether `incoming` leaves nothing of `queued` to hear.
fn merges_into(queued: &ControlMessage, incoming: &ControlMessage) -> bool {
    match (queued, incoming) {
        (ControlMessage::AllNotesOff, ControlMessage::AllNotesOff)
        | (ControlMessage::PitchBend { .. }, ControlMessage::PitchBend { .. })
        | (ControlMessage::ModWheel { .. }, ControlMessage::ModWheel { .. })
        | (ControlMessage::Pressure { .. }, ControlMessage::Pressure { .. }) => true,
        (
            ControlMessage::ControlChange {
                controller: left, ..
            },
            ControlMessage::ControlChange {
                controller: right, ..
            },
        ) => left == right,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use synth_core::midi::clock::MidiRealtimeEvent;
    use synth_prophet::rev2::{ControlMessage, Rev2Message};

    use super::{Admission, PERFORMANCE_QUEUE_CAPACITY, PerformanceQueue};

    fn on(note: u8) -> ControlMessage {
        ControlMessage::NoteOn {
            note,
            velocity: 1.0,
        }
    }

    fn off(note: u8) -> ControlMessage {
        ControlMessage::NoteOff { note }
    }

    fn send(queue: &PerformanceQueue, command: ControlMessage) -> Admission {
        match queue.try_send(command) {
            Ok(admission) => admission,
            Err(_) => panic!("event dropped"),
        }
    }

    fn fill_with_other_notes(queue: &PerformanceQueue, count: usize) {
        for index in 0..count {
            assert_eq!(send(queue, on(100 + (index % 20) as u8)), Admission::Queued);
        }
    }

    /// The next event, which is a shared one in these tests.
    fn receive(queue: &PerformanceQueue) -> Option<ControlMessage> {
        match queue.try_receive().ok()? {
            Rev2Message::Control(message) => Some(message),
            Rev2Message::Sequencer(message) => panic!("unexpected {message:?}"),
        }
    }

    fn drain(queue: &PerformanceQueue) -> Vec<ControlMessage> {
        core::iter::from_fn(|| receive(queue)).collect()
    }

    fn is_on(event: &ControlMessage, note: u8) -> bool {
        matches!(event, ControlMessage::NoteOn { note: n, velocity } if *n == note && *velocity > 0.0)
    }

    fn is_off(event: &ControlMessage, note: u8) -> bool {
        matches!(event, ControlMessage::NoteOff { note: n } if *n == note)
    }

    /// Final held state of `note` after applying `events` in order.
    fn held(events: &[ControlMessage], note: u8) -> bool {
        events.iter().fold(false, |held, event| {
            if is_on(event, note) {
                true
            } else if is_off(event, note) || matches!(event, ControlMessage::AllNotesOff) {
                false
            } else {
                held
            }
        })
    }

    #[test]
    fn deferred_release_never_overtakes_its_note_on() {
        let queue = PerformanceQueue::new();
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY - 1);
        send(&queue, on(60));
        assert_eq!(send(&queue, off(60)), Admission::Deferred);

        let events = drain(&queue);
        let on_at = events.iter().position(|e| is_on(e, 60)).unwrap();
        let off_at = events.iter().position(|e| is_off(e, 60)).unwrap();
        assert!(on_at < off_at);
        assert!(!held(&events, 60));
    }

    #[test]
    fn deferred_release_does_not_cut_a_later_retrigger() {
        let queue = PerformanceQueue::new();
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY - 1);
        send(&queue, on(60));
        assert_eq!(send(&queue, off(60)), Admission::Deferred);

        // Room opens, the player strikes the note again and holds it.
        let mut events = Vec::new();
        events.push(receive(&queue).unwrap());
        send(&queue, on(60));
        events.extend(drain(&queue));
        assert!(held(&events, 60));
    }

    #[test]
    fn repeated_overflows_of_one_note_keep_the_final_state() {
        let queue = PerformanceQueue::new();
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY - 1);
        send(&queue, on(60));
        send(&queue, off(60));
        let mut events = Vec::new();
        events.push(receive(&queue).unwrap());
        send(&queue, on(60));
        assert_eq!(send(&queue, off(60)), Admission::Deferred);
        events.extend(drain(&queue));
        assert!(!held(&events, 60));
    }

    #[test]
    fn deferred_all_notes_off_follows_queued_notes() {
        let queue = PerformanceQueue::new();
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY);
        assert_eq!(
            send(&queue, ControlMessage::AllNotesOff),
            Admission::Deferred
        );
        let events = drain(&queue);
        assert!(matches!(events.last(), Some(ControlMessage::AllNotesOff)));
        assert_eq!(events.len(), PERFORMANCE_QUEUE_CAPACITY + 1);
    }

    #[test]
    fn sustain_release_survives_a_full_queue() {
        let queue = PerformanceQueue::new();
        send(&queue, ControlMessage::SustainPedal { pressed: true });
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY - 1);
        assert_eq!(
            send(&queue, ControlMessage::SustainPedal { pressed: false }),
            Admission::Deferred
        );
        let events = drain(&queue);
        assert!(matches!(
            events.last(),
            Some(ControlMessage::SustainPedal { pressed: false })
        ));
    }

    #[test]
    fn controller_streams_keep_one_value_each() {
        let queue = PerformanceQueue::new();
        for step in 0..1_000 {
            let value = step as f32 / 1_000.0;
            send(&queue, ControlMessage::PitchBend { value });
            send(&queue, ControlMessage::Pressure { value });
            send(
                &queue,
                ControlMessage::ControlChange {
                    controller: 74,
                    value,
                },
            );
        }
        assert_eq!(queue.free(), PERFORMANCE_QUEUE_CAPACITY - 3);
        assert_eq!(send(&queue, on(60)), Admission::Queued);
        let events = drain(&queue);
        assert!(matches!(events[0], ControlMessage::PitchBend { value } if value == 0.999));
        assert!(is_on(&events[3], 60));
    }

    #[test]
    fn other_events_are_dropped_not_reordered_when_full() {
        let queue = PerformanceQueue::new();
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY);
        assert!(queue.try_send(on(60)).is_err());
    }

    #[test]
    fn clock_ticks_are_not_merged() {
        let queue = PerformanceQueue::new();
        for _ in 0..3 {
            send(
                &queue,
                ControlMessage::MidiRealtime(MidiRealtimeEvent::Start),
            );
        }
        assert_eq!(drain(&queue).len(), 3);
    }

    #[test]
    fn positions_survive_counter_wrap() {
        let queue = PerformanceQueue::new();
        queue.inner.lock(|inner| {
            let mut inner = inner.borrow_mut();
            inner.pushed = u32::MAX - 3;
            inner.popped = u32::MAX - 3;
        });
        fill_with_other_notes(&queue, PERFORMANCE_QUEUE_CAPACITY - 1);
        send(&queue, on(60));
        send(&queue, off(60));
        let events = drain(&queue);
        assert!(!held(&events, 60));
        assert_eq!(events.len(), PERFORMANCE_QUEUE_CAPACITY + 1);
    }
}
