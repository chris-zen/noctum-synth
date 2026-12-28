//! Follows MIDI clock while it comes, and only then.
//!
//! The engine in a slave mode waits for ticks, so an arpeggio would stand still
//! without a clock. The Micro has no setting for it: the first tick makes the
//! engine a slave, and half a second without one makes it its own master again.

use noctum_core::midi::clock::MidiClockMode;

/// Blocks without a tick after which the clock is gone: half a second, six
/// times the ticks' distance at the slowest tempo.
const LOSS_BLOCKS: u32 = 750;
/// Blocks that the first tick after a Start or Continue may take: 100 ms, more
/// than the ticks' distance at the slowest tempo.
const FIRST_TICK_BLOCKS: u32 = 150;

#[derive(Default)]
pub struct ClockWatch {
    /// While the clock is followed, the blocks since its last tick.
    quiet_blocks: Option<u32>,
}

impl ClockWatch {
    /// Notes a tick. Returns the mode to put the engine in before it gets the
    /// tick, if that changes.
    pub fn tick(&mut self) -> Option<MidiClockMode> {
        let was_following = self.quiet_blocks.replace(0).is_some();
        (!was_following).then_some(MidiClockMode::Slave)
    }

    /// Notes a Start or Continue, which ticks follow at once if there is a
    /// clock. Returns the mode to put the engine in before it gets the message,
    /// if that changes. Without a tick it is soon its own master again, and the
    /// sequence that was started plays at its own tempo.
    pub fn start(&mut self) -> Option<MidiClockMode> {
        if self.is_following() {
            return None;
        }
        self.quiet_blocks = Some(LOSS_BLOCKS - FIRST_TICK_BLOCKS);
        Some(MidiClockMode::Slave)
    }

    pub const fn is_following(&self) -> bool {
        self.quiet_blocks.is_some()
    }

    /// Notes that a block has passed. Returns the mode to put the engine in, if
    /// that changes.
    pub fn advance(&mut self) -> Option<MidiClockMode> {
        let quiet = self.quiet_blocks.as_mut()?;
        *quiet += 1;
        if *quiet < LOSS_BLOCKS {
            return None;
        }
        self.quiet_blocks = None;
        Some(MidiClockMode::Off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_followed_from_its_first_tick_until_it_stops() {
        let mut watch = ClockWatch::default();
        assert_eq!(watch.advance(), None);
        assert_eq!(watch.tick(), Some(MidiClockMode::Slave));
        assert_eq!(watch.tick(), None);
        for _ in 1..LOSS_BLOCKS {
            assert_eq!(watch.advance(), None);
        }
        assert_eq!(watch.advance(), Some(MidiClockMode::Off));
        assert_eq!(watch.advance(), None);
        assert_eq!(watch.tick(), Some(MidiClockMode::Slave));
    }

    #[test]
    fn a_start_without_ticks_is_soon_forgotten() {
        let mut watch = ClockWatch::default();
        assert_eq!(watch.start(), Some(MidiClockMode::Slave));
        for _ in 1..FIRST_TICK_BLOCKS {
            assert_eq!(watch.advance(), None);
        }
        assert_eq!(watch.advance(), Some(MidiClockMode::Off));

        // While ticks come, it changes nothing.
        watch.tick();
        assert_eq!(watch.start(), None);
        for _ in 0..FIRST_TICK_BLOCKS {
            assert_eq!(watch.advance(), None);
        }
    }

    #[test]
    fn the_slowest_clock_does_not_count_as_lost() {
        let mut watch = ClockWatch::default();
        watch.tick();
        // 30 beats per minute, 24 ticks a beat, 1500 blocks a second.
        for _ in 0..100 {
            for _ in 0..125 {
                assert_eq!(watch.advance(), None);
            }
            watch.tick();
        }
    }
}
