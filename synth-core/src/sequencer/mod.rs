//! A pattern sequencer for any instrument.
//!
//! A [`Pattern`] holds note rows, which play one note at a time, and parameter
//! rows, which move a parameter up and down from its own value. Each row has its
//! own steps, rate, direction and swing. The pattern loops, and its rows can
//! restart together when it does. [`PatternPlayer`] plays a pattern: it is
//! advanced once per audio frame, reports the notes that start and end, and has
//! the value of each parameter row. A [`PatternBank`] holds the patterns of a
//! layer, and the player goes from one to another at the end of a loop.
//!
//! A pattern plays with the transport, while keys are held, or a step per key,
//! and keys can transpose it: see [`KeySettings`].
//!
//! [`pattern`] has what a pattern holds and the small edits that change it,
//! [`bank`] has several of them, [`scale`] moves notes within a scale, [`timing`]
//! has rates, swing and the clock that turns a tempo or MIDI clock into
//! positions, [`player`] has the playback, and [`recorder`] writes played keys
//! into a pattern.

pub mod bank;
#[cfg(feature = "serde")]
mod file;
pub mod name;
pub mod pattern;
pub mod player;
pub mod recorder;
pub mod scale;
pub mod timing;

pub use bank::{BankEdit, MAX_PATTERNS, PatternBank, place_after_move};
pub use name::{NamePart, PatternName};
pub use pattern::{
    Direction, KeySettings, MAX_LOOP_LENGTH, MAX_PITCH_OFFSET, MAX_ROWS, MAX_STEPS, NoteStep,
    ParamSettings, ParamStep, ParamTarget, Pattern, PatternEdit, PatternLoop, PatternRow, Percent,
    RowKind, RowSettings, RowSteps, RunMode, ScaleSettings, StepLength, StepOffset, Transpose,
};
pub use player::{
    GLIDE_FRAMES, GateChange, GlideCurve, PatternEvent, PatternPlayer, PatternPosition, RowMask,
    RowValues,
};
pub use recorder::{KeyEvent, KeyPlace, PatternRecorder, RecordCursor, RecordMode, StepPlace};
pub use scale::{MIDDLE_C, Scale, ScaleKind};
pub use timing::{NoteValue, Rate, RateFeel, Swing};
