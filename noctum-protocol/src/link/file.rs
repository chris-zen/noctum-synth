//! A program in a `.syx` file: the frames that send it, without the answers.

use alloc::vec::Vec;

use crate::{
    format::Begin,
    link::{
        ANY_DEVICE, DEFAULT_BODY, Frame, Kind, Place, body_of, message_of,
        transfer::{self, INDEX_BYTES, Receiver},
    },
};

pub fn to_syx(instrument: u8, place: Place, program: &[u8]) -> Vec<u8> {
    let block = DEFAULT_BODY - INDEX_BYTES;
    let mut file = Vec::new();
    let mut push = |kind, body| {
        let frame = Frame {
            device: ANY_DEVICE,
            instrument,
            kind,
            seq: 0,
            body,
        };
        file.extend(frame.encode());
    };
    let mut begin = Begin::default();
    begin.set_address(place.address());
    begin.r#length = program.len() as u32;
    begin.r#crc = transfer::crc32(program);
    begin.r#block = block as u32;
    push(Kind::Begin, body_of(&begin));
    for index in 0..transfer::blocks(program.len(), block) {
        push(Kind::Block, transfer::block_body(program, block, index));
    }
    push(Kind::End, Vec::new());
    file
}

/// The instrument, the place and the program of a whole, undamaged file.
pub fn from_syx(file: &[u8]) -> Option<(u8, Place, Vec<u8>)> {
    let mut incoming: Option<(u8, Place, Receiver)> = None;
    for message in file.split_inclusive(|&b| b == 0xF7) {
        let frame = Frame::decode(message)?;
        match frame.kind {
            Kind::Begin => {
                let begin: Begin = message_of(&frame.body)?;
                let receiver =
                    Receiver::new(begin.r#length as usize, begin.r#crc, begin.r#block as usize)?;
                incoming = Some((frame.instrument, Place::of(begin.address())?, receiver));
            }
            Kind::Block => {
                incoming.as_mut()?.2.block(&frame.body);
            }
            Kind::End => {
                let (instrument, place, receiver) = incoming?;
                return Some((instrument, place, receiver.finish().ok()?.to_vec()));
            }
            _ => return None,
        }
    }
    None
}
