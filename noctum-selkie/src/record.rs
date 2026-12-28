//! A patch and its name as bytes, for a host that stores patches without files.
//!
//! | Offset | Bytes | Holds |
//! | --- | --- | --- |
//! | 0 | 1 | Version, [`RECORD_VERSION`] |
//! | 1 | 1 | Length of the name in bytes |
//! | 2 | 2 | Number of values |
//! | 4 | 24 | The name in UTF-8, then zeros |
//! | 28 | 4 each | Every parameter as an `f32`, in the order of [`ParamId::ALL`] |
//!
//! Numbers are little-endian. The order is frozen and grows only at its end (see
//! "Frozen format" in the crate's README), so a new parameter needs no new
//! version: a record that lacks one gets its default, and what a later build
//! added is passed over. A choice that this build does not know fails, as in a
//! patch file. The host adds a checksum.

use noctum_core::param::ParamKind;

use crate::{param::ParamId, patch::Patch};

pub const RECORD_VERSION: u8 = 1;
/// Bytes of the longest name.
pub const PATCH_NAME_CAPACITY: usize = 24;
/// Bytes that [`NamedPatch::encode`] writes.
pub const RECORD_LEN: usize = VALUES_OFFSET + VALUE_LEN * ParamId::ALL.len();

const NAME_OFFSET: usize = 4;
const VALUES_OFFSET: usize = NAME_OFFSET + PATCH_NAME_CAPACITY;
const VALUE_LEN: usize = size_of::<f32>();

pub type PatchName = heapless::String<PATCH_NAME_CAPACITY>;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NamedPatch {
    pub name: PatchName,
    pub patch: Patch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordError {
    /// Shorter than it says, or a name that is not text.
    Malformed,
    /// Of a version that this build does not know.
    UnsupportedVersion(u8),
    /// Such as an engine that a later build added.
    UnknownChoice(ParamId),
}

impl NamedPatch {
    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut record = [0; RECORD_LEN];
        record[0] = RECORD_VERSION;
        record[1] = self.name.len() as u8;
        record[2..NAME_OFFSET].copy_from_slice(&(ParamId::ALL.len() as u16).to_le_bytes());
        record[NAME_OFFSET..][..self.name.len()].copy_from_slice(self.name.as_bytes());
        let (values, _) = record[VALUES_OFFSET..].as_chunks_mut();
        for (id, bytes) in ParamId::ALL.into_iter().zip(values) {
            *bytes = self.patch.param(id).to_le_bytes();
        }
        record
    }

    /// Reads a record of this version from any build. Amounts are brought into
    /// their range. Bytes after the record are not looked at.
    pub fn decode(record: &[u8]) -> Result<Self, RecordError> {
        let Some((&[version, name_len, count_low, count_high], rest)) = record.split_first_chunk()
        else {
            return Err(RecordError::Malformed);
        };
        if version != RECORD_VERSION {
            return Err(RecordError::UnsupportedVersion(version));
        }
        let count = usize::from(u16::from_le_bytes([count_low, count_high]));
        let (name, values) = rest
            .split_at_checked(PATCH_NAME_CAPACITY)
            .ok_or(RecordError::Malformed)?;
        let name = name
            .get(..usize::from(name_len))
            .and_then(|name| core::str::from_utf8(name).ok())
            .and_then(|name| PatchName::try_from(name).ok())
            .ok_or(RecordError::Malformed)?;
        let values = values
            .get(..count * VALUE_LEN)
            .ok_or(RecordError::Malformed)?;
        let mut patch = Patch::DEFAULT;
        let (values, _) = values.as_chunks();
        for (id, bytes) in ParamId::ALL.into_iter().zip(values) {
            let value = f32::from_le_bytes(*bytes);
            let spec = id.spec();
            if matches!(spec.kind, ParamKind::Choice { .. }) && value > spec.max {
                return Err(RecordError::UnknownChoice(id));
            }
            patch.set_param(id, value);
        }
        Ok(Self { name, patch })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::FACTORY_PATCHES;

    use super::*;

    #[test]
    fn every_factory_patch_comes_back_as_it_was() {
        for factory in &FACTORY_PATCHES {
            let named = NamedPatch {
                name: PatchName::try_from(factory.name()).unwrap(),
                patch: factory.patch,
            };
            assert_eq!(NamedPatch::decode(&named.encode()), Ok(named));
        }
    }

    /// The layout of version 1, byte by byte: stored patches depend on it.
    #[test]
    fn the_layout_is_frozen() {
        let record = named("Ab").encode();
        assert_eq!(record[..4], [1, 2, 105, 0]);
        assert_eq!(record[4..8], *b"Ab\0\0");
        assert_eq!(record.len(), 28 + 4 * 105);
        // The tempo is the 27th parameter.
        let tempo: [u8; 4] = record[28 + 4 * 26..][..4].try_into().unwrap();
        assert_eq!(f32::from_le_bytes(tempo), Patch::DEFAULT.clock.bpm);
    }

    #[test]
    fn a_record_with_fewer_values_gets_defaults_for_the_rest() {
        let mut stored = named("Old");
        stored.patch.resonator.damping = 0.9;
        stored.patch.reverb.mix = 0.7;
        let mut record = stored.encode();
        // Up to and with the damping.
        let count = ParamId::ResonatorDamping as u8 + 1;
        record[2] = count;
        let end = VALUES_OFFSET + VALUE_LEN * usize::from(count);

        let read = NamedPatch::decode(&record[..end]).unwrap();
        assert_eq!(read.patch.resonator.damping, 0.9);
        assert_eq!(read.patch.reverb.mix, Patch::DEFAULT.reverb.mix);
    }

    #[test]
    fn values_of_a_later_build_are_passed_over() {
        let stored = named("Later");
        let mut record: Vec<u8> = stored.encode().into();
        record[2] += 1;
        assert_eq!(NamedPatch::decode(&record), Err(RecordError::Malformed));
        record.extend(1.0f32.to_le_bytes());
        assert_eq!(NamedPatch::decode(&record), Ok(stored));
    }

    #[test]
    fn amounts_out_of_range_are_brought_into_it() {
        let mut record = named("").encode();
        put(&mut record, ParamId::ExciterColour, f32::NAN);
        put(&mut record, ParamId::ExciterShape, 1e9);
        put(&mut record, ParamId::ExciterEngine, -1.0);
        let patch = NamedPatch::decode(&record).unwrap().patch;
        assert_eq!(patch, patch.validated());
        assert_eq!(patch.exciter.colour, Patch::DEFAULT.exciter.colour);
    }

    #[test]
    fn a_choice_of_a_later_build_fails_as_in_a_file() {
        for id in [ParamId::ExciterEngine, ParamId::Mod8Destination] {
            let mut record = named("").encode();
            put(&mut record, id, id.spec().max);
            assert!(NamedPatch::decode(&record).is_ok());
            put(&mut record, id, id.spec().max + 1.0);
            assert_eq!(
                NamedPatch::decode(&record),
                Err(RecordError::UnknownChoice(id))
            );
        }
    }

    #[test]
    fn what_is_not_a_record_is_refused() {
        let record = named("Name").encode();
        for length in 0..RECORD_LEN {
            assert_eq!(
                NamedPatch::decode(&record[..length]),
                Err(RecordError::Malformed)
            );
        }
        let with = |offset: usize, byte| {
            let mut record = record;
            record[offset] = byte;
            NamedPatch::decode(&record)
        };
        assert_eq!(with(0, 2), Err(RecordError::UnsupportedVersion(2)));
        assert_eq!(with(1, 25), Err(RecordError::Malformed));
        assert_eq!(with(4, 0xff), Err(RecordError::Malformed));
    }

    fn put(record: &mut [u8; RECORD_LEN], id: ParamId, value: f32) {
        let offset = VALUES_OFFSET + VALUE_LEN * id as usize;
        record[offset..][..VALUE_LEN].copy_from_slice(&value.to_le_bytes());
    }

    fn named(name: &str) -> NamedPatch {
        NamedPatch {
            name: PatchName::try_from(name).unwrap(),
            patch: Patch::DEFAULT,
        }
    }
}
