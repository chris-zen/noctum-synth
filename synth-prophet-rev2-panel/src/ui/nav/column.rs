//! Builds the columns of a frame in the buffers that hold their words.

use crate::ui::{
    nav::format::Text,
    widgets::column::{Column, LONG_LIST, Widget, list_top},
};

/// The visible part of one column's list.
pub(crate) type Entries = [&'static str; LONG_LIST];

/// The words of one column.
#[derive(Default)]
pub(crate) struct Cell {
    pub(crate) text: Text,
    pub(crate) entries: Entries,
}

/// A knob at `position`, with the value `write` puts under it.
pub(crate) fn knob<'a>(
    cell: &'a mut Cell,
    label: &'a str,
    position: f32,
    bipolar: bool,
    write: impl FnOnce(&mut Text),
) -> Column<'a> {
    cell.text.clear();
    write(&mut cell.text);
    let widget = Widget::Knob {
        value: position,
        bipolar,
        text: &cell.text,
    };
    Column { label, widget }
}

/// A list of `count` choices in `rows` rows. Only the entries in view are
/// named.
pub(crate) fn list<'a>(
    cell: &'a mut Cell,
    label: &'a str,
    count: usize,
    selected: usize,
    rows: usize,
    name: impl Fn(usize) -> &'static str,
) -> Column<'a> {
    let selected = selected.min(count.saturating_sub(1));
    let top = list_top(selected, count, rows);
    let shown = (count - top).min(rows).min(cell.entries.len());
    for (offset, entry) in cell.entries.iter_mut().take(shown).enumerate() {
        *entry = name(top + offset);
    }
    let widget = Widget::List {
        options: &cell.entries[..shown],
        selected: selected - top,
    };
    Column { label, widget }
}
