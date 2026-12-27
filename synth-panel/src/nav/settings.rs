//! The state of the settings pages: which tab is open, what each item holds and
//! what is waiting for Apply.

use heapless::{String, Vec};

use crate::{
    nav::{fit, input::Turn, stepped},
    settings::{
        Apply, ItemKind, MAX_CHOICES, MAX_PAGES, NAME_LEN, PageSpec, QR_BYTES, QR_MAX_SIZE,
        SettingChange, TEXT_LEN,
    },
    views::settings::{Dialog, QrCode, Settings},
    widgets::{
        COLUMNS,
        column::{Column, LONG_LIST, Widget, list_top},
        switch::Toggle,
    },
};

/// The switch whose chip is Apply.
const APPLY_COLUMN: usize = COLUMNS - 1;

/// Changes one Apply can send.
pub const MAX_APPLIED: usize = MAX_PAGES * COLUMNS;

/// The visible options of each column's choice.
pub type Entries<'a> = [[&'a str; LONG_LIST]; COLUMNS];

#[derive(Default)]
pub struct SettingsPages {
    spec: &'static [PageSpec],
    titles: Vec<&'static str, MAX_PAGES>,
    tab: usize,
    items: [[Item; COLUMNS]; MAX_PAGES],
    /// Items the project took away for now.
    hidden: [[bool; COLUMNS]; MAX_PAGES],
}

#[derive(Default)]
enum Item {
    #[default]
    Empty,
    Choice(Choice),
    Text(String<TEXT_LEN>),
    Button {
        armed: bool,
    },
    Qr(Qr),
}

struct Choice {
    options: Vec<String<NAME_LEN>, MAX_CHOICES>,
    /// The option under the cursor.
    cursor: usize,
    /// The option the project has.
    active: usize,
}

struct Qr {
    size: u8,
    bits: Vec<u8, QR_BYTES>,
}

impl SettingsPages {
    /// Pages for `spec`, which has at most [`MAX_PAGES`] and four items each;
    /// the rest is ignored.
    pub fn new(spec: &'static [PageSpec]) -> Self {
        let spec = &spec[..spec.len().min(MAX_PAGES)];
        let mut pages = Self {
            spec,
            ..Self::default()
        };
        for (page, page_spec) in spec.iter().enumerate() {
            let _ = pages.titles.push(page_spec.title);
            for (item, item_spec) in page_spec.items.iter().take(COLUMNS).enumerate() {
                pages.items[page][item] = match item_spec.kind {
                    ItemKind::Choice { options, .. } | ItemKind::Value { options, .. } => {
                        Item::Choice(Choice::new(options))
                    }
                    ItemKind::Info { .. } => Item::Text(String::new()),
                    ItemKind::Action { .. } => Item::Button { armed: false },
                    ItemKind::Qr => Item::Qr(Qr {
                        size: 0,
                        bits: Vec::new(),
                    }),
                };
            }
        }
        pages
    }

    pub fn has_pages(&self) -> bool {
        !self.spec.is_empty()
    }

    pub fn tab(&self) -> usize {
        self.tab
    }

    pub fn turn_tab(&mut self, detents: i8) {
        self.disarm();
        self.tab = stepped(self.tab, detents, self.spec.len());
    }

    /// Turns the encoder of `column`. A choice that applies at once says so.
    pub fn turn(&mut self, column: usize, turn: Turn) -> Option<SettingChange> {
        self.disarm();
        let (page, apply) = (self.tab, self.apply_of(column)?);
        let Some(Item::Choice(choice)) = self.item_mut(page, column) else {
            return None;
        };
        choice.cursor = stepped(choice.cursor, turn.detents, choice.options.len());
        if apply == Apply::Now && choice.cursor != choice.active {
            choice.active = choice.cursor;
            return Some(change(page, column, choice.cursor));
        }
        None
    }

    /// Pushes the switch of `column`: what its chip says. That is a button, or
    /// Apply, which sends every choice that waits.
    pub fn push(&mut self, column: usize) -> Vec<SettingChange, MAX_APPLIED> {
        let page = self.tab;
        let mut changes = Vec::new();
        if self.is_hidden(page, column) {
            return changes;
        }
        match self
            .spec
            .get(page)
            .and_then(|page| page.items.get(column))
            .map(|item| item.kind)
        {
            Some(ItemKind::Action { confirm, .. }) => {
                self.disarm();
                if confirm.is_some() {
                    self.items[page][column] = Item::Button { armed: true };
                } else {
                    let _ = changes.push(change(page, column, 1));
                }
            }
            _ if self.shows_apply(column) => return self.apply(),
            _ => {}
        }
        changes
    }

    /// Whether the chip of `column` is Apply: the last one, on a page with a
    /// choice that waits, unless a button has it.
    fn shows_apply(&self, column: usize) -> bool {
        column == APPLY_COLUMN
            && self.has_deferred()
            && !matches!(
                self.spec[self.tab].items.get(column).map(|item| item.kind),
                Some(ItemKind::Action { .. })
            )
    }

    /// What every choice waiting for Apply asks for. They are now the active
    /// ones.
    pub fn apply(&mut self) -> Vec<SettingChange, MAX_APPLIED> {
        self.disarm();
        let mut changes = Vec::new();
        for (page, items) in self.items.iter_mut().enumerate().take(self.spec.len()) {
            for (column, item) in items.iter_mut().enumerate() {
                if let Item::Choice(choice) = item
                    && waits(self.spec, page, column)
                    && choice.cursor != choice.active
                {
                    choice.active = choice.cursor;
                    let _ = changes.push(change(page, column, choice.cursor));
                }
            }
        }
        changes
    }

    /// Whether any choice waits for Apply.
    pub fn pending(&self) -> bool {
        self.items
            .iter()
            .enumerate()
            .take(self.spec.len())
            .any(|(page, items)| {
                items.iter().enumerate().any(|(column, item)| {
                    matches!(item, Item::Choice(choice)
                        if waits(self.spec, page, column) && choice.cursor != choice.active)
                })
            })
    }

    /// Whether a dialog waits for its answer.
    pub fn is_asking(&self) -> bool {
        self.items
            .iter()
            .flatten()
            .any(|item| matches!(item, Item::Button { armed: true }))
    }

    /// Answers yes: what the button asked for.
    pub fn confirm(&mut self) -> Option<SettingChange> {
        let (page, column) = self.items.iter().enumerate().find_map(|(page, items)| {
            let column = items
                .iter()
                .position(|item| matches!(item, Item::Button { armed: true }))?;
            Some((page, column))
        })?;
        self.disarm();
        Some(change(page, column, 1))
    }

    /// Answers no.
    pub fn cancel(&mut self) {
        self.disarm();
    }

    /// Takes back a button that was armed.
    fn disarm(&mut self) {
        for item in self.items.iter_mut().flatten() {
            if let Item::Button { armed } = item {
                *armed = false;
            }
        }
    }

    /// Replaces the options of a choice. The cursor and the active option stay
    /// where they are, if there is still an option there.
    pub fn set_choices(&mut self, page: usize, item: usize, names: &[&str]) {
        if let Some(Item::Choice(choice)) = self.item_mut(page, item) {
            choice.options.clear();
            for name in names.iter().take(MAX_CHOICES) {
                let _ = choice.options.push(fit(name));
            }
            let last = choice.options.len().saturating_sub(1);
            choice.cursor = choice.cursor.min(last);
            choice.active = choice.active.min(last);
        }
    }

    /// The project has option `index`: the cursor goes there too.
    pub fn set_active(&mut self, page: usize, item: usize, index: usize) {
        if let Some(Item::Choice(choice)) = self.item_mut(page, item) {
            let index = index.min(choice.options.len().saturating_sub(1));
            choice.active = index;
            choice.cursor = index;
        }
    }

    /// Shows or takes away an item, such as a button that only makes sense
    /// while something is true. A hidden item draws nothing and ignores its
    /// encoder.
    pub fn set_visible(&mut self, page: usize, item: usize, visible: bool) {
        if let Some(hidden) = self.hidden.get_mut(page).and_then(|row| row.get_mut(item)) {
            *hidden = !visible;
        }
        self.disarm();
    }

    fn is_hidden(&self, page: usize, item: usize) -> bool {
        self.hidden
            .get(page)
            .and_then(|row| row.get(item))
            .copied()
            .unwrap_or(false)
    }

    pub fn set_text(&mut self, page: usize, item: usize, text: &str) {
        if let Some(Item::Text(current)) = self.item_mut(page, item) {
            *current = fit(text);
        }
    }

    /// A QR code of `size` modules a side, with `modules` row by row, most
    /// significant bit first. An empty or oversized one is dropped.
    pub fn set_qr(&mut self, page: usize, item: usize, size: usize, modules: &[u8]) {
        if let Some(Item::Qr(qr)) = self.item_mut(page, item) {
            qr.bits.clear();
            qr.size = 0;
            let bytes = (size * size).div_ceil(8);
            if size == 0 || size > QR_MAX_SIZE || modules.len() < bytes {
                return;
            }
            if qr.bits.extend_from_slice(&modules[..bytes]).is_ok() {
                qr.size = size as u8;
            }
        }
    }

    fn item_mut(&mut self, page: usize, item: usize) -> Option<&mut Item> {
        self.items.get_mut(page)?.get_mut(item)
    }

    fn apply_of(&self, column: usize) -> Option<Apply> {
        match self.spec.get(self.tab)?.items.get(column)?.kind {
            ItemKind::Choice { apply, .. } | ItemKind::Value { apply, .. } => Some(apply),
            _ => None,
        }
    }

    /// The open page. `entries` hold the words of its choices.
    pub fn view<'a>(&'a self, entries: &'a mut Entries<'a>) -> Settings<'a> {
        let mut columns: [Option<Column<'a>>; COLUMNS] = [None; COLUMNS];
        let mut toggles = [None; COLUMNS];
        let mut qr = None;
        let mut dialog = None;
        if let Some(page) = self.spec.get(self.tab) {
            // Columns that a wide text covers.
            let mut covered = 0;
            for (index, (spec, entry)) in page.items.iter().zip(entries.iter_mut()).enumerate() {
                if index < covered || self.hidden[self.tab][index] {
                    continue;
                }
                let mut label = spec.label;
                let widget = match (&self.items[self.tab][index], spec.kind) {
                    (Item::Choice(choice), ItemKind::Value { .. }) => Some(choice.value()),
                    (Item::Choice(choice), _) => Some(choice.widget(entry)),
                    (Item::Text(text), ItemKind::Info { span }) => {
                        let span = usize::from(span).clamp(1, COLUMNS - index);
                        covered = index + span;
                        Some(Widget::Text {
                            text,
                            span: span as u8,
                        })
                    }
                    (Item::Button { armed }, ItemKind::Action { button, confirm }) => {
                        if *armed {
                            dialog = Some(Dialog {
                                button,
                                question: confirm.unwrap_or(""),
                            });
                        }
                        toggles[index] = Some(Toggle {
                            label: button,
                            on: false,
                        });
                        // The chip is the button: a label over nothing says
                        // nothing.
                        label = "";
                        Some(Widget::Text { text: "", span: 1 })
                    }
                    (Item::Qr(code), _) => {
                        qr = Some((
                            index,
                            QrCode {
                                label: spec.label,
                                size: code.size,
                                modules: &code.bits,
                            },
                        ));
                        None
                    }
                    _ => None,
                };
                columns[index] = widget.map(|widget| Column { label, widget });
            }
        }
        if self.shows_apply(APPLY_COLUMN) {
            toggles[APPLY_COLUMN] = Some(Toggle {
                label: "Apply",
                on: self.pending(),
            });
        }
        Settings {
            tabs: &self.titles,
            tab: self.tab,
            columns,
            toggles,
            qr,
            dialog,
        }
    }

    /// Whether the open page has a choice that waits for Apply.
    fn has_deferred(&self) -> bool {
        self.spec.get(self.tab).is_some_and(|page| {
            (0..page.items.len().min(COLUMNS)).any(|column| waits(self.spec, self.tab, column))
        })
    }
}

impl Choice {
    fn new(options: &[&str]) -> Self {
        let mut choice = Self {
            options: Vec::new(),
            cursor: 0,
            active: 0,
        };
        for name in options.iter().take(MAX_CHOICES) {
            let _ = choice.options.push(fit(name));
        }
        choice
    }

    /// The option under the cursor alone.
    fn value(&self) -> Widget<'_> {
        Widget::Value {
            text: self.options.get(self.cursor).map_or("", |name| name),
            selected: self.cursor,
            count: self.options.len(),
        }
    }

    /// The options in view, with the cursor and the active one among them.
    fn widget<'a>(&'a self, entry: &'a mut [&'a str; LONG_LIST]) -> Widget<'a> {
        let count = self.options.len();
        let top = list_top(self.cursor, count, LONG_LIST);
        let shown = count.saturating_sub(top).min(LONG_LIST);
        for (slot, option) in entry.iter_mut().zip(&self.options[top..top + shown]) {
            *slot = option;
        }
        Widget::Choice {
            options: &entry[..shown],
            selected: self.cursor.saturating_sub(top),
            active: self
                .active
                .checked_sub(top)
                .filter(|&position| position < shown),
        }
    }
}

fn waits(spec: &[PageSpec], page: usize, column: usize) -> bool {
    matches!(
        spec[page].items[column].kind,
        ItemKind::Choice {
            apply: Apply::OnApply,
            ..
        } | ItemKind::Value {
            apply: Apply::OnApply,
            ..
        }
    )
}

fn change(page: usize, item: usize, value: usize) -> SettingChange {
    SettingChange {
        page: page as u8,
        item: item as u8,
        value: value as u8,
    }
}
