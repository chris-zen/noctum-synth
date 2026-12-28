//! Builds the columns of a frame in the buffers that hold their words.

use noctum_core::param::{ParamIndex, ParamKind, ParamSpec};

use crate::{
    nav::{format::Text, values::Values},
    widgets::column::{Column, LONG_LIST, Widget, list_top},
};

/// The visible part of one column's list.
pub type Entries = [&'static str; LONG_LIST];

/// The words of one column.
#[derive(Default)]
pub struct Cell {
    pub text: Text,
    pub entries: Entries,
}

/// A knob at `position`, with the value `write` puts under it.
pub fn knob<'a>(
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
pub fn list<'a>(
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

/// What the spec of a parameter says: a knob for a number, which `write` puts
/// under it, or a list for a choice.
pub fn parameter<'a>(
    cell: &'a mut Cell,
    label: &'a str,
    id: impl Into<ParamIndex>,
    values: &Values,
    rows: usize,
    write: impl FnOnce(&mut Text, &ParamSpec, f32),
) -> Column<'a> {
    let id = id.into();
    let spec = values.spec(id);
    if let Some(ParamKind::Choice { count, label: name }) = spec.map(|spec| spec.kind) {
        return list(cell, label, count, values.choice(id), rows, name);
    }
    let bipolar = spec.is_some_and(|spec| spec.min < 0.0);
    knob(cell, label, values.position(id), bipolar, |text| {
        if let Some(spec) = spec {
            write(text, spec, values.get(id));
        }
    })
}
