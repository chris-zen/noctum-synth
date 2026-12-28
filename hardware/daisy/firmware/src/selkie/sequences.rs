//! The sequences of the factory patches, as the engine plays them.
//!
//! Each has a bank of patterns of its own, built once at start: a program change
//! then only hands the engine another one, where building a pattern would take
//! longer than its block has to spare. A user patch has no sequence.

use core::mem::MaybeUninit;

use noctum_core::sequencer::PatternBank;
use noctum_selkie::{FACTORY_PATCHES, SynthEngine};

/// A bank for each of [`FACTORY_PATCHES`], in their order.
pub type FactoryBanks = [Option<&'static mut PatternBank>; FACTORY_PATCHES.len()];

/// Writes the sequence of factory patch `number`, which exists, into `slot`.
#[inline(never)]
pub fn build(
    slot: &'static mut MaybeUninit<PatternBank>,
    number: usize,
) -> &'static mut PatternBank {
    let bank = PatternBank::init_in_place(slot);
    *bank.selected_mut() = FACTORY_PATCHES[number].pattern();
    bank
}

/// The banks, but for the one that the engine has.
pub struct Sequences {
    shelf: FactoryBanks,
    /// The factory patch whose bank the engine has.
    lent: Option<u8>,
}

impl Sequences {
    pub const fn new(shelf: FactoryBanks) -> Self {
        Self { shelf, lent: None }
    }

    /// Has the engine play the sequence of factory patch `number`, or none. If
    /// the transport is on, it starts at once; the sequence that already plays
    /// goes on.
    pub fn play<Memory: AsMut<[f32]>>(
        &mut self,
        engine: &mut SynthEngine<Memory>,
        number: Option<u8>,
    ) {
        if number == self.lent {
            return;
        }
        let next = number.and_then(|number| self.shelf.get_mut(usize::from(number))?.take());
        let lent = number.filter(|_| next.is_some());
        engine.set_patterns(next);
        // The one that it had, if it had one.
        if let Some(old) = self.lent
            && let Some(bank) = engine.take_used_patterns()
        {
            self.shelf[usize::from(old)] = Some(bank);
        }
        self.lent = lent;
    }
}
