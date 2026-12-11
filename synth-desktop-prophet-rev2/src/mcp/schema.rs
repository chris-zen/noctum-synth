//! Schemas for tool arguments that are read by hand.
//!
//! Notes, modulation slots and times accept a number or text. Declaring the
//! field as a JSON value would give clients no type at all, so they guessed
//! (one client declared note lists as strings). These types only describe the
//! arguments; parsing stays in `parse_note`, `parse_route` and `parse_time`.

use schemars::JsonSchema;

/// A note: MIDI number 0-127, or a name where C3 is middle C (MIDI 60).
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum NoteSchema {
    Number(u8),
    Name(String),
}

/// A modulation slot: 1-8, or one of mod_wheel, pressure, breath, velocity, footswitch.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum SlotSchema {
    Number(u8),
    Name(String),
}

/// A time: seconds, or text such as "1:23".
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum TimeSchema {
    Seconds(f64),
    Text(String),
}

/// A parameter value: a number, a toggle, or a choice label.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum ParamValueSchema {
    Number(f64),
    Toggle(bool),
    Choice(String),
}

/// A note of the reference as `transcribe` lists them: an index, or a range such as "3-5".
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum NoteRangeSchema {
    Index(u32),
    Range(String),
}
