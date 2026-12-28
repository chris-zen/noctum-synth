//! The pieces the views share: a column above each value encoder, the switch
//! below it, and the title and rules around them.

pub mod chrome;
pub mod column;
pub mod switch;
pub mod tabs;

use crate::SCREEN_WIDTH;

/// Value encoders, and so columns.
pub const COLUMNS: usize = 4;
pub const COLUMN_WIDTH: i32 = SCREEN_WIDTH as i32 / COLUMNS as i32;
