//! Queues to the audio thread and back.

use parking_lot::Mutex;
use rtrb::PushError;

/// Queues `item`, waiting for room while somebody reads the queue. Without a
/// reader, as after an audio session that failed to start, a full queue drops
/// it: the next session gets the whole sound again.
pub fn push_waiting<T>(sender: &Mutex<rtrb::Producer<T>>, item: T) {
    let mut pending = item;
    loop {
        let (result, abandoned) = {
            let mut sender = sender.lock();
            (sender.push(pending), sender.is_abandoned())
        };
        match result {
            Err(PushError::Full(item)) if !abandoned => {
                pending = item;
                // The lock is free here, so that a new audio session can replace
                // the queue meanwhile.
                std::thread::yield_now();
            }
            _ => return,
        }
    }
}
