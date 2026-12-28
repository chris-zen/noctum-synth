//! Working copies of a sound for an AI client.
//!
//! A buffer is a patch the AI edits, renders and compares without touching
//! the live synth. When it is done it applies the buffer, which replaces the
//! live program in one step (and one history entry).

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Buffers open at once; opening another drops the one unused the longest.
pub const MAX_BUFFERS: usize = 8;
/// A buffer nobody used for this long is gone.
pub const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// A working copy: `S` is the patch with whatever else of the instrument goes with it.
#[derive(Clone)]
pub struct Buffer<S> {
    pub sound: S,
    /// What it was made from, for replies and renders.
    pub name: String,
    used: Instant,
}

impl<S> Buffer<S> {
    pub fn new(sound: S, name: String) -> Self {
        Self {
            sound,
            name,
            used: Instant::now(),
        }
    }
}

/// The buffers of one instrument.
pub struct Buffers<S> {
    map: BTreeMap<String, Buffer<S>>,
    counter: u32,
}

impl<S> Default for Buffers<S> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
            counter: 0,
        }
    }
}

impl<S: Clone> Buffers<S> {
    /// Opens a buffer and returns its id (`buf1`, `buf2`, ...).
    pub fn create(&mut self, buffer: Buffer<S>) -> String {
        self.forget_idle(Instant::now());
        while self.map.len() >= MAX_BUFFERS {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, buffer)| buffer.used)
                .map(|(id, _)| id.clone());
            match oldest {
                Some(id) => self.map.remove(&id),
                None => break,
            };
        }
        self.counter += 1;
        let id = format!("buf{}", self.counter);
        self.map.insert(id.clone(), buffer);
        id
    }

    /// Takes a buffer out to work on it; give it back with [`Self::put`].
    pub fn take(&mut self, id: &str) -> Result<Buffer<S>, String> {
        self.take_at(id, Instant::now())
    }

    fn take_at(&mut self, id: &str, now: Instant) -> Result<Buffer<S>, String> {
        self.forget_idle(now);
        self.map.remove(id).ok_or_else(|| {
            format!(
                "No buffer {id:?}. Buffers are lost after {} minutes unused or when the app \
                 closes; open one with new_buffer",
                IDLE_LIMIT.as_secs() / 60
            )
        })
    }

    pub fn put(&mut self, id: &str, mut buffer: Buffer<S>) {
        buffer.used = Instant::now();
        self.map.insert(id.to_owned(), buffer);
    }

    /// A copy of a buffer, for renders, if it exists.
    pub fn peek(&self, id: &str) -> Option<Buffer<S>> {
        self.map
            .get(id)
            .filter(|buffer| buffer.used.elapsed() < IDLE_LIMIT)
            .cloned()
    }

    fn forget_idle(&mut self, now: Instant) {
        self.map
            .retain(|_, buffer| now.duration_since(buffer.used) < IDLE_LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::mcp::buffers::{Buffer, Buffers, IDLE_LIMIT, MAX_BUFFERS};

    #[test]
    fn ids_are_not_reused_and_the_least_recently_used_buffer_goes_first() {
        let mut buffers = Buffers::default();
        let first = buffers.create(buffer());
        for _ in 1..MAX_BUFFERS {
            buffers.create(buffer());
        }
        // Using the first one makes the second the oldest.
        let taken = buffers.take(&first).unwrap();
        buffers.put(&first, taken);
        let newest = buffers.create(buffer());
        assert_eq!(newest, format!("buf{}", MAX_BUFFERS + 1));
        assert!(buffers.peek(&first).is_some());
        assert!(buffers.peek("buf2").is_none());
    }

    #[test]
    fn an_idle_buffer_expires_with_an_explanation() {
        let mut buffers = Buffers::default();
        let id = buffers.create(buffer());
        let later = Instant::now() + IDLE_LIMIT + Duration::from_secs(1);
        let error = buffers.take_at(&id, later).err().unwrap();
        assert!(error.contains("new_buffer"), "{error}");
    }

    fn buffer() -> Buffer<()> {
        Buffer::new((), "x".into())
    }
}
