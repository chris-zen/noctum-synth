//! Which program a Bank Select and a Program Change ask for, and where it goes.

use noctum_core::midi::MidiChannel;

use crate::instrument::{LayerId, MultiMode};

/// Banks of 128 programs that a Rev2 has.
pub const BANK_COUNT: u8 = 8;

/// What a host does on a Program Change, with and without Multi Mode.
///
/// In Multi Mode each channel has a bank of its own. Without it, every channel
/// selects the same one.
#[derive(Debug, Clone)]
pub struct ProgramChanges {
    any_channel: ProgramSelection,
    channels: [ProgramSelection; MidiChannel::COUNT as usize],
}

impl ProgramChanges {
    /// Starts every bank selection at `bank`, such as that of the last program.
    pub fn new(bank: u8) -> Self {
        Self {
            any_channel: ProgramSelection::new(bank),
            channels: core::array::from_fn(|_| ProgramSelection::new(bank)),
        }
    }

    /// Takes a Bank Select: controller 0 or 32. Returns whether it was one, for
    /// a bank that exists.
    pub fn bank_select(
        &mut self,
        multi_mode: Option<MultiMode>,
        channel: MidiChannel,
        controller: u8,
        value: u8,
    ) -> bool {
        self.selection(multi_mode, channel)
            .bank_select(controller, value)
    }

    /// Takes a Program Change and returns what to load, or `None` for a channel
    /// that plays no layer.
    pub fn program_change(
        &mut self,
        multi_mode: Option<MultiMode>,
        channel: MidiChannel,
        program: u8,
    ) -> Option<ProgramChange> {
        let target = match multi_mode {
            Some(multi_mode) => ProgramTarget::Layer(multi_mode.layer(channel)?),
            None => ProgramTarget::Whole,
        };
        let selection = self.selection(multi_mode, channel);
        selection.commit();
        Some(ProgramChange {
            bank: selection.current_bank(),
            program,
            target,
        })
    }

    fn selection(
        &mut self,
        multi_mode: Option<MultiMode>,
        channel: MidiChannel,
    ) -> &mut ProgramSelection {
        match multi_mode {
            Some(_) => &mut self.channels[usize::from(channel.index())],
            None => &mut self.any_channel,
        }
    }
}

/// A stored program to load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramChange {
    pub bank: u8,
    pub program: u8,
    pub target: ProgramTarget,
}

/// Where a program goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramTarget {
    /// Both layers and the keyboard mode are loaded.
    Whole,
    /// Layer A of the program is loaded into this layer.
    Layer(LayerId),
}

/// The bank that CC 0 and CC 32 select for the next Program Change. Senders use
/// either or both, so one that is not zero counts more.
#[derive(Debug, Clone)]
pub struct ProgramSelection {
    current_bank: u8,
    cc0_pending: Option<u8>,
    cc32_pending: Option<u8>,
}

impl ProgramSelection {
    pub fn new(current_bank: u8) -> Self {
        Self {
            current_bank: if current_bank < BANK_COUNT {
                current_bank
            } else {
                0
            },
            cc0_pending: None,
            cc32_pending: None,
        }
    }

    /// Observe CC0 (controller=0) or CC32 (controller=32).
    /// Returns false for another controller or an out-of-range bank.
    pub fn bank_select(&mut self, controller: u8, value: u8) -> bool {
        if value >= BANK_COUNT {
            return false;
        }
        match controller {
            0 => self.cc0_pending = Some(value),
            32 => self.cc32_pending = Some(value),
            _ => return false,
        }
        true
    }

    pub fn requested_bank(&self) -> u8 {
        resolve(self.cc0_pending, self.cc32_pending, self.current_bank)
    }

    /// Keeps the requested bank for the next Program Change. A host that may
    /// have to drop this one commits only once it has not.
    pub fn commit(&mut self) {
        let bank = resolve(self.cc0_pending, self.cc32_pending, self.current_bank);
        self.current_bank = bank;
        self.cc0_pending = None;
        self.cc32_pending = None;
    }

    pub fn current_bank(&self) -> u8 {
        self.current_bank
    }
}

fn resolve(cc0: Option<u8>, cc32: Option<u8>, fallback: u8) -> u8 {
    match (cc0, cc32) {
        (None, None) => fallback,
        (Some(v), None) if v == 0 => 0,
        (None, Some(v)) if v == 0 => 0,
        (Some(0), Some(0)) => 0,
        (Some(v), _) if v != 0 => v,
        (_, Some(v)) if v != 0 => v,
        _ => fallback,
    }
}

impl Default for ProgramSelection {
    fn default() -> Self {
        Self::new(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANNEL_A: MidiChannel = MidiChannel::from_index(15);
    const CHANNEL_B: MidiChannel = MidiChannel::from_index(0);
    const OTHER: MidiChannel = MidiChannel::from_index(1);
    const MULTI_MODE: Option<MultiMode> = Some(MultiMode::new(CHANNEL_A));

    #[test]
    fn without_multi_mode_every_channel_loads_whole_programs_from_one_bank() {
        let mut changes = ProgramChanges::new(3);
        let whole = |bank, program| {
            Some(ProgramChange {
                bank,
                program,
                target: ProgramTarget::Whole,
            })
        };
        assert_eq!(changes.program_change(None, OTHER, 7), whole(3, 7));
        assert!(changes.bank_select(None, CHANNEL_A, 0, 5));
        assert_eq!(changes.program_change(None, CHANNEL_B, 127), whole(5, 127));
        assert_eq!(changes.program_change(None, OTHER, 0), whole(5, 0));
    }

    #[test]
    fn in_multi_mode_each_channel_loads_its_layer_from_its_own_bank() {
        let mut changes = ProgramChanges::new(1);
        let layer = |bank, program, layer| {
            Some(ProgramChange {
                bank,
                program,
                target: ProgramTarget::Layer(layer),
            })
        };
        assert!(changes.bank_select(MULTI_MODE, CHANNEL_A, 32, 4));
        assert!(changes.bank_select(MULTI_MODE, CHANNEL_B, 0, 6));
        assert!(changes.bank_select(MULTI_MODE, OTHER, 0, 7));
        let mut change = |channel| changes.program_change(MULTI_MODE, channel, 9);
        assert_eq!(change(CHANNEL_A), layer(4, 9, LayerId::A));
        assert_eq!(change(CHANNEL_B), layer(6, 9, LayerId::B));
        assert_eq!(change(OTHER), None, "it plays no layer");
        assert_eq!(change(CHANNEL_A), layer(4, 9, LayerId::A));
    }

    #[test]
    fn the_banks_of_multi_mode_and_the_one_without_it_are_apart() {
        let mut changes = ProgramChanges::new(0);
        changes.bank_select(MULTI_MODE, CHANNEL_A, 0, 2);
        changes.bank_select(None, CHANNEL_A, 0, 3);
        let mut bank = |multi_mode| {
            let change = changes.program_change(multi_mode, CHANNEL_A, 0);
            change.unwrap().bank
        };
        assert_eq!((bank(MULTI_MODE), bank(None)), (2, 3));
    }

    #[test]
    fn only_a_bank_select_for_a_bank_that_exists_counts() {
        let mut changes = ProgramChanges::new(2);
        assert!(!changes.bank_select(None, CHANNEL_A, 0, BANK_COUNT));
        assert!(!changes.bank_select(None, CHANNEL_A, 1, 4));
        assert_eq!(changes.program_change(None, CHANNEL_A, 0).unwrap().bank, 2);
    }

    #[test]
    fn accepts_cc0_or_cc32_style_pairs() {
        let mut selection = ProgramSelection::default();
        assert!(selection.bank_select(0, 5));
        assert!(selection.bank_select(32, 0));
        assert_eq!(selection.requested_bank(), 5);
        selection.commit();
        assert_eq!(selection.current_bank(), 5);

        assert!(selection.bank_select(0, 0));
        assert!(selection.bank_select(32, 3));
        assert_eq!(selection.requested_bank(), 3);
        selection.commit();
        assert_eq!(selection.current_bank(), 3);
    }

    #[test]
    fn zero_selects_bank_zero_and_invalid_values_do_not_replace_it() {
        let mut selection = ProgramSelection::default();
        selection.bank_select(0, 7);
        selection.commit();
        assert!(selection.bank_select(0, 0));
        assert!(!selection.bank_select(0, 8));
        assert_eq!(selection.requested_bank(), 0);
        selection.commit();
        assert_eq!(selection.current_bank(), 0);
    }

    #[test]
    fn pending_bank_remains_until_commit() {
        let mut selection = ProgramSelection::default();
        selection.bank_select(0, 6);
        assert_eq!(selection.requested_bank(), 6);
        assert_eq!(selection.requested_bank(), 6);
        assert_eq!(selection.current_bank(), 0);
        selection.commit();
        assert_eq!(selection.current_bank(), 6);
    }

    #[test]
    fn starts_from_persisted_bank() {
        let selection = ProgramSelection::new(7);
        assert_eq!(selection.requested_bank(), 7);
        assert_eq!(selection.current_bank(), 7);
    }

    #[test]
    fn single_controller_zero_reselects_bank_zero() {
        let mut selection = ProgramSelection::default();
        selection.bank_select(0, 3);
        selection.commit();
        assert_eq!(selection.current_bank(), 3);

        selection.bank_select(0, 0);
        assert_eq!(selection.requested_bank(), 0);
        selection.commit();
        assert_eq!(selection.current_bank(), 0);
    }

    #[test]
    fn first_controller_zero_then_second_nonzero_uses_nonzero() {
        let mut selection = ProgramSelection::default();
        selection.bank_select(0, 0);
        selection.bank_select(32, 5);
        assert_eq!(selection.requested_bank(), 5);
        selection.commit();
        assert_eq!(selection.current_bank(), 5);
    }
}
