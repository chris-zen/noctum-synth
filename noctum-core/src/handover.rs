//! Large data that a host lends an engine and gets back.

/// What an engine holds of a kind of data that it neither copies nor frees: the
/// one in use, the one that waits to follow it, and those to give back.
///
/// `T` is how the host hands it over: a reference to memory of its own, or a
/// `Box`. The host collects what is no longer used with [`Self::take_used`]
/// often enough that there are never more than two; others are dropped here.
pub struct Handover<T> {
    current: Option<T>,
    waiting: Option<T>,
    used: heapless::Vec<T, 2>,
}

impl<T> Default for Handover<T> {
    fn default() -> Self {
        Self {
            current: None,
            waiting: None,
            used: heapless::Vec::new(),
        }
    }
}

impl<T> Handover<T> {
    pub const fn current(&self) -> Option<&T> {
        self.current.as_ref()
    }

    pub const fn current_mut(&mut self) -> Option<&mut T> {
        self.current.as_mut()
    }

    /// What waits for [`Self::advance`].
    pub const fn waiting(&self) -> Option<&T> {
        self.waiting.as_ref()
    }

    pub const fn waiting_mut(&mut self) -> Option<&mut T> {
        self.waiting.as_mut()
    }

    /// Uses `data` from now on, or nothing. What waits still does.
    pub fn replace(&mut self, data: Option<T>) {
        let replaced = core::mem::replace(&mut self.current, data);
        self.retire(replaced);
    }

    /// Lets `data`, or nothing, wait in place of what did.
    pub fn queue(&mut self, data: Option<T>) {
        let replaced = core::mem::replace(&mut self.waiting, data);
        self.retire(replaced);
    }

    /// Uses what waited, or nothing if nothing did.
    pub fn advance(&mut self) {
        let waiting = self.waiting.take();
        self.replace(waiting);
    }

    /// Returns `data` to the host, which lent it only to have something taken
    /// out of it.
    pub fn give_back(&mut self, data: T) {
        self.retire(Some(data));
    }

    /// Something that is no longer used, for the host to take back.
    pub fn take_used(&mut self) -> Option<T> {
        self.used.pop()
    }

    fn retire(&mut self, data: Option<T>) {
        if let Some(data) = data {
            let _ = self.used.push(data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_comes_back_once_the_next_is_used() {
        let mut handover = Handover::default();
        handover.replace(Some(1));
        handover.queue(Some(2));
        assert_eq!(
            (handover.current(), handover.waiting()),
            (Some(&1), Some(&2))
        );
        assert_eq!(handover.take_used(), None);
        handover.advance();
        assert_eq!((handover.current(), handover.waiting()), (Some(&2), None));
        assert_eq!(handover.take_used(), Some(1));
        assert_eq!(handover.take_used(), None);
    }

    #[test]
    fn data_that_never_got_its_turn_comes_back_too() {
        let mut handover = Handover::default();
        handover.queue(Some(1));
        handover.queue(Some(2));
        assert_eq!(handover.take_used(), Some(1));
        assert_eq!(handover.waiting(), Some(&2));
    }

    #[test]
    fn data_that_is_given_back_leaves_the_rest_in_use() {
        let mut handover = Handover::default();
        handover.replace(Some(1));
        handover.queue(Some(2));
        handover.give_back(3);
        assert_eq!(handover.take_used(), Some(3));
        assert_eq!(
            (handover.current(), handover.waiting()),
            (Some(&1), Some(&2))
        );
    }

    #[test]
    fn nothing_can_follow_too() {
        let mut handover = Handover::default();
        handover.replace(Some(1));
        handover.queue(None);
        assert_eq!(handover.current(), Some(&1));
        handover.advance();
        assert_eq!(handover.current(), None);
        assert_eq!(handover.take_used(), Some(1));
    }
}
