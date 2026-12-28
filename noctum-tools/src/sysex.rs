//! SysEx message framing for host MIDI tools.

use noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN;

const SYSEX_START: u8 = 0xf0;
const SYSEX_END: u8 = 0xf7;

fn is_system_byte_during_sysex(byte: u8) -> bool {
    byte >= 0xf1 && byte != SYSEX_END
}

/// Incrementally reassembles `F0 … F7` frames from arbitrary MIDI byte chunks.
#[derive(Debug, Default)]
pub struct SysexAssembler {
    buffer: Vec<u8>,
}

impl SysexAssembler {
    pub fn new() -> Self {
        Self {
            buffer: Vec::with_capacity(PROGRAM_DATA_SYSEX_LEN),
        }
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut completed = Vec::new();
        for &byte in bytes {
            if self.buffer.is_empty() {
                if byte != SYSEX_START {
                    continue;
                }
                self.buffer.push(byte);
                continue;
            }

            if byte == SYSEX_START {
                self.buffer.clear();
                self.buffer.push(byte);
                continue;
            }

            if is_system_byte_during_sysex(byte) {
                continue;
            }

            self.buffer.push(byte);
            if byte == SYSEX_END {
                completed.push(self.buffer.clone());
                self.buffer.clear();
            } else if self.buffer.len() >= PROGRAM_DATA_SYSEX_LEN {
                self.buffer.clear();
            }
        }
        completed
    }
}

pub fn iter_messages(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    SysexMessages { bytes, index: 0 }
}

struct SysexMessages<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl<'a> Iterator for SysexMessages<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        while self.index < self.bytes.len() {
            if self.bytes[self.index] != SYSEX_START {
                self.index += 1;
                continue;
            }
            let start = self.index;
            self.index += 1;
            while self.index < self.bytes.len() {
                let byte = self.bytes[self.index];
                self.index += 1;
                if byte == SYSEX_END {
                    return Some(&self.bytes[start..self.index]);
                }
                if byte == SYSEX_START {
                    self.index -= 1;
                    break;
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::{
        StoredProgram,
        midi::{PROGRAM_DATA_SYSEX_LEN, PROGRAM_EDIT_BUFFER_SYSEX_LEN, encode},
    };

    use super::{SysexAssembler, iter_messages};

    const MESSAGE: [u8; 7] = [0xf0, 0x01, 0x2f, 0x05, 0x00, 0x00, 0xf7];

    #[test]
    fn assembler_accepts_single_chunk() {
        let mut assembler = SysexAssembler::new();
        let messages = assembler.push(&MESSAGE);
        assert_eq!(messages, vec![MESSAGE.to_vec()]);
        assert!(assembler.push(&[]).is_empty());
    }

    #[test]
    fn assembler_accepts_split_chunks() {
        let mut assembler = SysexAssembler::new();
        assert!(assembler.push(&MESSAGE[..3]).is_empty());
        assert!(assembler.push(&MESSAGE[3..5]).is_empty());
        let messages = assembler.push(&MESSAGE[5..]);
        assert_eq!(messages, vec![MESSAGE.to_vec()]);
    }

    #[test]
    fn assembler_skips_garbage_prefix() {
        let mut assembler = SysexAssembler::new();
        assert!(
            assembler
                .push(&[0x90, 0x3c, 0x7f, MESSAGE[0], MESSAGE[1], MESSAGE[2]])
                .is_empty()
        );
        let messages = assembler.push(&MESSAGE[3..]);
        assert_eq!(messages, vec![MESSAGE.to_vec()]);
    }

    #[test]
    fn assembler_abandons_truncated_frame_on_nested_start() {
        let mut assembler = SysexAssembler::new();
        assert!(assembler.push(&[0xf0, 0x01, 0x02]).is_empty());
        let messages = assembler.push(&MESSAGE);
        assert_eq!(messages, vec![MESSAGE.to_vec()]);
    }

    #[test]
    fn assembler_drops_oversized_incomplete_frame() {
        let mut assembler = SysexAssembler::new();
        let mut oversized = vec![0xf0];
        oversized.extend(std::iter::repeat_n(0x00, PROGRAM_DATA_SYSEX_LEN));
        assert!(assembler.push(&oversized).is_empty());
        let messages = assembler.push(&MESSAGE);
        assert_eq!(messages, vec![MESSAGE.to_vec()]);
    }

    #[test]
    fn assembler_returns_every_message_in_one_chunk() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&MESSAGE);
        stream.extend_from_slice(&MESSAGE);
        let mut assembler = SysexAssembler::new();
        let messages = assembler.push(&stream);
        assert_eq!(messages, vec![MESSAGE.to_vec(), MESSAGE.to_vec()]);
    }

    #[test]
    fn assembler_ignores_realtime_clock_during_sysex() {
        let mut assembler = SysexAssembler::new();
        assert!(assembler.push(&MESSAGE[..4]).is_empty());
        assert!(assembler.push(&[0xf8, 0xf8]).is_empty());
        let messages = assembler.push(&MESSAGE[4..]);
        assert_eq!(messages, vec![MESSAGE.to_vec()]);
    }

    #[test]
    fn assembler_reassembles_fragmented_program_data_dump() {
        let stored = StoredProgram::default();
        let mut message = vec![0_u8; PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(1, 9, &stored, &mut message).unwrap();

        let mut assembler = SysexAssembler::new();
        let mut completed = Vec::new();
        for chunk in message.chunks(3) {
            completed.extend(assembler.push(chunk));
        }
        assert_eq!(completed, vec![message]);
    }

    #[test]
    fn assembler_reassembles_fragmented_edit_buffer_dump() {
        let stored = StoredProgram::default();
        let mut message = vec![0_u8; PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        encode::program_edit_buffer(&stored, &mut message).unwrap();

        let mut assembler = SysexAssembler::new();
        let mut completed = Vec::new();
        for chunk in message.chunks(5) {
            completed.extend(assembler.push(chunk));
        }
        assert_eq!(completed, vec![message]);
    }

    #[test]
    fn iter_messages_matches_assembler_output() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&[0x90, 0x3c, 0x7f]);
        stream.extend_from_slice(&MESSAGE);
        stream.extend_from_slice(&MESSAGE);

        let collected: Vec<_> = iter_messages(&stream)
            .map(|message| message.to_vec())
            .collect();
        assert_eq!(collected, vec![MESSAGE.to_vec(), MESSAGE.to_vec()]);
    }
}
