//! A NOR flash in memory whose power can fail in the middle of an operation.
//!
//! It panics when a store does what must never happen: touch another part of
//! the flash or a sector that is not its own, set bits by programming, or
//! program a sector whose erase was cut short.

use std::{cell::RefCell, rc::Rc, vec, vec::Vec};

use crate::flash::{CHIMERA_REGION, CHIMERA_SECTORS, PAGE_SIZE, ProgramFlash, SECTOR_SIZE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerIsOff;

/// Clones share the memory.
#[derive(Clone)]
pub struct TestFlash {
    state: Rc<RefCell<State>>,
}

#[derive(Clone)]
struct State {
    bytes: Vec<u8>,
    /// Sectors that are somebody else's.
    foreign: Vec<usize>,
    /// Sectors whose last erase was cut short. They may read as erased.
    half_erased: Vec<usize>,
    /// Sectors where nothing can be programmed any more.
    worn_out: Vec<usize>,
    erases: Vec<u32>,
    changes: usize,
    is_off: bool,
    /// Operations that change something until power fails in one, and how that
    /// one leaves the flash.
    cut: Option<(usize, u32)>,
}

impl Default for TestFlash {
    fn default() -> Self {
        Self::new()
    }
}

impl TestFlash {
    /// Erased.
    pub fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                bytes: vec![0xff; CHIMERA_SECTORS * SECTOR_SIZE],
                foreign: Vec::new(),
                half_erased: Vec::new(),
                worn_out: Vec::new(),
                erases: vec![0; CHIMERA_SECTORS],
                changes: 0,
                is_off: false,
                cut: None,
            })),
        }
    }

    /// Another flash with the same in it.
    pub fn copy(&self) -> Self {
        Self {
            state: Rc::new(RefCell::new(self.state.borrow().clone())),
        }
    }

    /// Power fails after `operations` more that change something, during the
    /// next. `how` picks what that one leaves behind.
    pub fn cut_after(&self, operations: usize, how: u32) {
        self.state.borrow_mut().cut = Some((operations, how));
    }

    /// Returns whether power had failed.
    pub fn power_on(&self) -> bool {
        let mut state = self.state.borrow_mut();
        state.cut = None;
        core::mem::take(&mut state.is_off)
    }

    /// Operations so far that changed something.
    pub fn changes(&self) -> usize {
        self.state.borrow().changes
    }

    pub fn most_erases(&self) -> u32 {
        *self.state.borrow().erases.iter().max().unwrap()
    }

    pub fn wear_out(&self, sector: usize) {
        self.state.borrow_mut().worn_out.push(sector);
    }

    /// Puts data into a sector that the store may not touch from then on.
    pub fn put_foreign(&self, sector: usize, data: &[u8]) {
        let mut state = self.state.borrow_mut();
        let start = sector * SECTOR_SIZE;
        state.bytes[start..start + data.len()].copy_from_slice(data);
        state.foreign.push(sector);
    }

    pub fn sector(&self, sector: usize) -> Vec<u8> {
        self.state.borrow().bytes[sector * SECTOR_SIZE..][..SECTOR_SIZE].to_vec()
    }

    pub fn flip_bit(&self, sector: usize, offset: usize) {
        self.state.borrow_mut().bytes[sector * SECTOR_SIZE + offset] ^= 1;
    }
}

impl State {
    fn offset(address: u32, length: usize) -> usize {
        assert!(
            CHIMERA_REGION.contains(address, length),
            "outside the region: {address:#x}"
        );
        (address - CHIMERA_REGION.start) as usize
    }

    /// Counts an operation, and tells how power fails in it if it does.
    fn begin_change(&mut self, sector: usize) -> Result<Option<u32>, PowerIsOff> {
        if self.is_off {
            return Err(PowerIsOff);
        }
        assert!(
            !self.foreign.contains(&sector),
            "sector {sector} is not ours"
        );
        self.changes += 1;
        match &mut self.cut {
            Some((0, how)) => {
                self.is_off = true;
                Ok(Some(*how))
            }
            Some((operations, _)) => {
                *operations -= 1;
                Ok(None)
            }
            None => Ok(None),
        }
    }
}

impl ProgramFlash for TestFlash {
    type Error = PowerIsOff;

    fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), PowerIsOff> {
        let state = self.state.borrow();
        if state.is_off {
            return Err(PowerIsOff);
        }
        let start = State::offset(address, output.len());
        output.copy_from_slice(&state.bytes[start..start + output.len()]);
        Ok(())
    }

    fn erase_sector(&mut self, address: u32) -> Result<(), PowerIsOff> {
        let mut state = self.state.borrow_mut();
        let start = State::offset(address, SECTOR_SIZE);
        assert_eq!(start % SECTOR_SIZE, 0);
        let sector = start / SECTOR_SIZE;
        let cut = state.begin_change(sector)?;
        state.half_erased.retain(|half| *half != sector);
        state.erases[sector] += 1;
        let bytes = &mut state.bytes[start..start + SECTOR_SIZE];
        let Some(how) = cut else {
            bytes.fill(0xff);
            return Ok(());
        };
        let mut random = Random(how);
        match how % 5 {
            // Not begun.
            0 => return Err(PowerIsOff),
            // The chip programs all bits before it erases them.
            1 => bytes.fill(0),
            2 => bytes
                .iter_mut()
                .for_each(|byte| *byte |= random.number() as u8),
            3 => bytes[SECTOR_SIZE / 2..].fill(0xff),
            // It reads as erased and is not.
            _ => bytes.fill(0xff),
        }
        state.half_erased.push(sector);
        Err(PowerIsOff)
    }

    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), PowerIsOff> {
        let mut state = self.state.borrow_mut();
        let start = State::offset(address, data.len());
        let sector = start / SECTOR_SIZE;
        assert_eq!(start / PAGE_SIZE, (start + data.len() - 1) / PAGE_SIZE);
        assert!(
            !state.half_erased.contains(&sector),
            "sector {sector} was not erased properly"
        );
        let cut = state.begin_change(sector)?;
        if state.worn_out.contains(&sector) {
            return Ok(());
        }
        let bytes = &mut state.bytes[start..start + data.len()];
        for (old, new) in bytes.iter().zip(data) {
            assert_eq!(old & new, *new, "programming cannot set bits");
        }
        let Some(how) = cut else {
            bytes.copy_from_slice(data);
            return Ok(());
        };
        // Some bytes are there, one in part, and the rest is not.
        let mut random = Random(how);
        let whole = match how % 3 {
            0 => 0,
            1 => data.len(),
            _ => random.number() as usize % data.len(),
        };
        bytes[..whole].copy_from_slice(&data[..whole]);
        if let Some(byte) = bytes.get_mut(whole) {
            *byte &= data[whole] | random.number() as u8;
        }
        Err(PowerIsOff)
    }
}

/// Xorshift.
pub struct Random(pub u32);

impl Random {
    pub fn number(&mut self) -> u32 {
        // Zero would stay zero.
        self.0 = self.0.max(1).wrapping_mul(0x9e37_79b1);
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 >> 8
    }

    pub fn below(&mut self, limit: usize) -> usize {
        self.number() as usize % limit
    }
}
