//! The state of the settings pages: which tab is open, what each item holds and
//! what is waiting for Apply.

use heapless::{String, Vec};

use crate::ui::{
    nav::{input::Turn, parameters::stepped},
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
pub(crate) const MAX_APPLIED: usize = MAX_PAGES * COLUMNS;

/// The visible options of each column's choice.
pub(crate) type Entries<'a> = [[&'a str; LONG_LIST]; COLUMNS];

#[derive(Default)]
pub(crate) struct SettingsPages {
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
    pub(crate) fn new(spec: &'static [PageSpec]) -> Self {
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

    pub(crate) fn has_pages(&self) -> bool {
        !self.spec.is_empty()
    }

    pub(crate) fn tab(&self) -> usize {
        self.tab
    }

    pub(crate) fn turn_tab(&mut self, detents: i8) {
        self.disarm();
        self.tab = stepped(self.tab, detents, self.spec.len());
    }

    /// Turns the encoder of `column`. A choice that applies at once says so.
    pub(crate) fn turn(&mut self, column: usize, turn: Turn) -> Option<SettingChange> {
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
    pub(crate) fn push(&mut self, column: usize) -> Vec<SettingChange, MAX_APPLIED> {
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
    pub(crate) fn apply(&mut self) -> Vec<SettingChange, MAX_APPLIED> {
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
    pub(crate) fn pending(&self) -> bool {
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
    pub(crate) fn is_asking(&self) -> bool {
        self.items
            .iter()
            .flatten()
            .any(|item| matches!(item, Item::Button { armed: true }))
    }

    /// Answers yes: what the button asked for.
    pub(crate) fn confirm(&mut self) -> Option<SettingChange> {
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
    pub(crate) fn cancel(&mut self) {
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
    pub(crate) fn set_choices(&mut self, page: usize, item: usize, names: &[&str]) {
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
    pub(crate) fn set_active(&mut self, page: usize, item: usize, index: usize) {
        if let Some(Item::Choice(choice)) = self.item_mut(page, item) {
            let index = index.min(choice.options.len().saturating_sub(1));
            choice.active = index;
            choice.cursor = index;
        }
    }

    /// Shows or takes away an item, such as a button that only makes sense
    /// while something is true. A hidden item draws nothing and ignores its
    /// encoder.
    pub(crate) fn set_visible(&mut self, page: usize, item: usize, visible: bool) {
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

    pub(crate) fn set_text(&mut self, page: usize, item: usize, text: &str) {
        if let Some(Item::Text(current)) = self.item_mut(page, item) {
            current.clear();
            for letter in text.chars() {
                if current.push(letter).is_err() {
                    break;
                }
            }
        }
    }

    /// A QR code of `size` modules a side, with `modules` row by row, most
    /// significant bit first. An empty or oversized one is dropped.
    pub(crate) fn set_qr(&mut self, page: usize, item: usize, size: usize, modules: &[u8]) {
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
    pub(crate) fn view<'a>(&'a self, entries: &'a mut Entries<'a>) -> Settings<'a> {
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

/// `name`, cut to what is kept, at a letter boundary.
fn fit(name: &str) -> String<NAME_LEN> {
    let mut kept = String::new();
    for letter in name.chars() {
        if kept.push(letter).is_err() {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{string::String, vec::Vec};

    use crate::ui::{
        SCREEN_HEIGHT,
        nav::{Action, Buffers, Input, Instrument, Nav},
        settings::{Apply, ItemKind, ItemSpec, PageSpec, SettingChange},
        testing::{Band, UNTOUCHED, WIDTH, pixels},
        views::{frame::View, status_bar::STATUS_BAR_HEIGHT},
        widgets::column::Widget,
    };

    static SPEC: [PageSpec; 3] = [
        PageSpec {
            title: "Audio",
            items: &[ItemSpec {
                label: "Output",
                kind: ItemKind::Choice {
                    options: &["Onboard", "USB"],
                    apply: Apply::Now,
                },
            }],
        },
        PageSpec {
            title: "MIDI",
            items: &[
                ItemSpec {
                    label: "Input",
                    kind: ItemKind::Choice {
                        options: &["Auto", "Keys", "Pads"],
                        apply: Apply::OnApply,
                    },
                },
                ItemSpec {
                    label: "Channel",
                    kind: ItemKind::Choice {
                        options: &["Omni", "1", "2"],
                        apply: Apply::Now,
                    },
                },
            ],
        },
        PageSpec {
            title: "System",
            items: &[
                ItemSpec {
                    label: "Address",
                    kind: ItemKind::Info { span: 1 },
                },
                ItemSpec {
                    label: "Power",
                    kind: ItemKind::Action {
                        button: "Shutdown",
                        confirm: Some("Sure?"),
                    },
                },
                ItemSpec {
                    label: "Wi-Fi",
                    kind: ItemKind::Qr,
                },
            ],
        },
    ];
    const AUDIO: u8 = 0;
    const MIDI: u8 = 1;
    const SYSTEM: u8 = 2;

    /// Settings is the last of the five views of one layer.
    fn nav() -> Nav {
        let mut nav = Nav::new(Instrument {
            voices: 4,
            layers: 1,
        });
        nav.set_settings(&SPEC);
        for input in [
            Input::Press,
            Input::Hold,
            Input::Release,
            Input::Turn(4),
            Input::Press,
            Input::Release,
        ] {
            nav.handle(input);
        }
        nav
    }

    fn page<R>(nav: &Nav, read: impl FnOnce(&crate::ui::views::settings::Settings) -> R) -> R {
        let mut buffers = Buffers::default();
        let View::Settings(page) = nav.frame(&mut buffers).view else {
            panic!("not the settings");
        };
        read(&page)
    }

    fn changes(nav: &mut Nav) -> Vec<SettingChange> {
        let mut changes = Vec::new();
        while let Some(action) = nav.next_action() {
            match action {
                Action::Setting(change) => changes.push(change),
                _ => panic!("settings ask only for settings"),
            }
        }
        changes
    }

    fn change(page: u8, item: u8, value: u8) -> SettingChange {
        SettingChange { page, item, value }
    }

    /// Whether the Apply chip is lit, or `None` where the page has none.
    fn apply_chip(nav: &Nav) -> Option<bool> {
        page(nav, |page| {
            page.toggles[3].map(|chip| {
                assert_eq!(chip.label, "Apply");
                chip.on
            })
        })
    }

    fn click(nav: &mut Nav) {
        nav.handle(Input::Press);
        nav.handle(Input::Release);
    }

    fn push(nav: &mut Nav, column: usize) {
        nav.handle(Input::ValuePress(column));
        nav.handle(Input::ValueRelease(column));
    }

    static VALUE_SPEC: [PageSpec; 1] = [PageSpec {
        title: "Remote",
        items: &[
            ItemSpec {
                label: "Channel",
                kind: ItemKind::Value {
                    options: &["Omni", "1", "2"],
                    apply: Apply::Now,
                },
            },
            ItemSpec {
                label: "Restart",
                kind: ItemKind::Action {
                    button: "Reboot",
                    confirm: None,
                },
            },
        ],
    }];

    #[test]
    fn a_value_shows_only_the_option_under_the_cursor_and_reports_each_change() {
        let mut nav = Nav::new(Instrument {
            voices: 4,
            layers: 1,
        });
        nav.set_settings(&VALUE_SPEC);
        for input in [
            Input::Press,
            Input::Hold,
            Input::Release,
            Input::Turn(4),
            Input::Press,
            Input::Release,
        ] {
            nav.handle(input);
        }
        let shown = |nav: &Nav| {
            page(nav, |page| match page.columns[0].map(|c| c.widget) {
                Some(Widget::Value {
                    text,
                    selected,
                    count,
                }) => (String::from(text), selected, count),
                other => panic!("not a value: {other:?}"),
            })
        };
        assert_eq!(shown(&nav), (String::from("Omni"), 0, 3));
        nav.handle(Input::ValueTurn(0, 1));
        assert_eq!(shown(&nav), (String::from("1"), 1, 3));
        assert_eq!(changes(&mut nav), [change(0, 0, 1)]);
        nav.handle(Input::ValueTurn(0, 5));
        assert_eq!(shown(&nav), (String::from("2"), 2, 3));
        assert_eq!(changes(&mut nav), [change(0, 0, 2)]);
        // The project can set it too.
        nav.set_active(0, 0, 0);
        assert_eq!(shown(&nav).0, "Omni");
        // A button has no label over nothing.
        let label = page(&nav, |page| page.columns[1].map(|c| String::from(c.label)));
        assert_eq!(label.as_deref(), Some(""));
    }

    #[test]
    fn the_menu_ends_with_the_settings_which_open_on_the_first_tab() {
        let nav = nav();
        assert!(page(&nav, |page| page.tabs == ["Audio", "MIDI", "System"]));
        assert_eq!(page(&nav, |page| page.tab), 0);
    }

    #[test]
    fn a_choice_that_applies_at_once_reports_each_new_option_once() {
        let mut nav = nav();
        nav.handle(Input::ValueTurn(0, 1));
        assert_eq!(changes(&mut nav), [change(AUDIO, 0, 1)]);
        // At the end of the list nothing moves, so nothing is reported.
        nav.handle(Input::ValueTurn(0, 1));
        assert_eq!(changes(&mut nav), []);
        nav.handle(Input::ValueTurn(0, -1));
        assert_eq!(changes(&mut nav), [change(AUDIO, 0, 0)]);
    }

    #[test]
    fn a_choice_that_waits_lights_apply_and_is_sent_by_the_last_switch() {
        let mut nav = nav();
        nav.handle(Input::Turn(1));
        assert_eq!(apply_chip(&nav), Some(false));

        nav.handle(Input::ValueTurn(0, 2));
        assert_eq!(changes(&mut nav), [], "nothing is sent while browsing");
        assert_eq!(apply_chip(&nav), Some(true));

        // The control encoder only moves through the tabs.
        click(&mut nav);
        assert_eq!(changes(&mut nav), []);

        push(&mut nav, 3);
        assert_eq!(changes(&mut nav), [change(MIDI, 0, 2)]);
        assert_eq!(apply_chip(&nav), Some(false));
        push(&mut nav, 3);
        assert_eq!(changes(&mut nav), [], "applied once");
    }

    #[test]
    fn turning_back_to_the_active_option_cancels_the_wait() {
        let mut nav = nav();
        nav.handle(Input::Turn(1));
        nav.handle(Input::ValueTurn(0, 1));
        nav.handle(Input::ValueTurn(0, -1));
        assert_eq!(apply_chip(&nav), Some(false));
        push(&mut nav, 3);
        assert_eq!(changes(&mut nav), []);
    }

    #[test]
    fn apply_is_shown_only_where_something_waits_for_it() {
        let mut nav = nav();
        assert_eq!(apply_chip(&nav), None);
        nav.handle(Input::Turn(1));
        assert!(apply_chip(&nav).is_some());
        nav.handle(Input::Turn(1));
        assert_eq!(apply_chip(&nav), None);
    }

    #[test]
    fn a_waiting_choice_is_applied_from_another_page_too() {
        let mut nav = nav();
        nav.handle(Input::Turn(1));
        nav.handle(Input::ValueTurn(0, 1));
        nav.handle(Input::ValueTurn(1, 1));
        nav.handle(Input::Turn(-1));
        assert_eq!(changes(&mut nav), [change(MIDI, 1, 1)]);
        push(&mut nav, 3);
        assert_eq!(changes(&mut nav), [], "no Apply chip on this page");
        nav.handle(Input::Turn(1));
        assert_eq!(apply_chip(&nav), Some(true), "still waiting");
        push(&mut nav, 3);
        assert_eq!(changes(&mut nav), [change(MIDI, 0, 1)]);
    }

    #[test]
    fn a_button_that_confirms_opens_a_dialog_until_answered() {
        let mut nav = nav();
        nav.handle(Input::Turn(2));
        let asked = |nav: &Nav| {
            page(nav, |page| {
                page.dialog
                    .is_some_and(|dialog| (dialog.button, dialog.question) == ("Shutdown", "Sure?"))
            })
        };

        push(&mut nav, 1);
        assert_eq!(changes(&mut nav), []);
        assert!(asked(&nav));
        // The second encoder says yes.
        nav.handle(Input::ValuePress(1));
        nav.handle(Input::ValueRelease(1));
        assert_eq!(changes(&mut nav), [change(SYSTEM, 1, 1)]);
        assert!(!asked(&nav));

        // Anything else says no, and nothing happens.
        push(&mut nav, 1);
        nav.handle(Input::ValueTurn(2, 1));
        assert!(!asked(&nav));
        assert_eq!(changes(&mut nav), []);
        push(&mut nav, 1);
        nav.handle(Input::Turn(1));
        assert!(!asked(&nav));
        assert_eq!(changes(&mut nav), []);
    }

    #[test]
    fn the_project_sets_the_options_the_active_one_and_the_words() {
        let mut nav = nav();
        nav.handle(Input::Turn(1));
        nav.set_choices(MIDI.into(), 0, &["Auto", "A very long device name indeed"]);
        nav.set_active(MIDI.into(), 0, 1);
        nav.set_text(SYSTEM.into(), 0, "usb0\n192.168.42.1");

        let (options, selected, active) = page(&nav, |page| {
            match page.columns[0].map(|column| column.widget) {
                Some(Widget::Choice {
                    options,
                    selected,
                    active,
                }) => (
                    options
                        .iter()
                        .map(|&name| String::from(name))
                        .collect::<Vec<_>>(),
                    selected,
                    active,
                ),
                _ => panic!("not a choice"),
            }
        });
        assert_eq!(options, ["Auto", "A very long device n"]);
        assert_eq!((selected, active), (1, Some(1)));

        nav.handle(Input::Turn(1));
        let text = page(&nav, |page| {
            match page.columns[0].map(|column| column.widget) {
                Some(Widget::Text { text, .. }) => String::from(text),
                _ => panic!("not text"),
            }
        });
        assert_eq!(text, "usb0\n192.168.42.1");
    }

    #[test]
    fn options_that_go_away_move_the_cursor_to_the_last() {
        let mut nav = nav();
        nav.handle(Input::Turn(1));
        nav.handle(Input::ValueTurn(0, 2));
        nav.set_choices(MIDI.into(), 0, &["Auto", "Keys"]);
        let selected = page(&nav, |page| {
            match page.columns[0].map(|column| column.widget) {
                Some(Widget::Choice { selected, .. }) => selected,
                _ => panic!("not a choice"),
            }
        });
        assert_eq!(selected, 1);
    }

    #[test]
    fn a_long_list_scrolls_with_the_cursor() {
        let mut nav = nav();
        nav.handle(Input::Turn(1));
        let names: Vec<String> = (0..17).map(|n| std::format!("Ch {n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        nav.set_choices(MIDI.into(), 1, &names);
        nav.handle(Input::ValueTurn(1, 16));
        let (first, selected) = page(&nav, |page| match page.columns[1].map(|c| c.widget) {
            Some(Widget::Choice {
                options, selected, ..
            }) => (String::from(options[0]), selected),
            _ => panic!("not a choice"),
        });
        assert_eq!(first, "Ch 8");
        assert_eq!(selected, 8);
    }

    static WIDE: [PageSpec; 1] = [PageSpec {
        title: "Wi-Fi",
        items: &[
            ItemSpec {
                label: "Join",
                kind: ItemKind::Info { span: 2 },
            },
            ItemSpec {
                label: "Covered",
                kind: ItemKind::Info { span: 1 },
            },
            ItemSpec {
                label: "Scan",
                kind: ItemKind::Qr,
            },
        ],
    }];

    #[test]
    fn a_wide_text_covers_the_item_next_to_it() {
        let mut nav = Nav::new(Instrument {
            voices: 4,
            layers: 1,
        });
        nav.set_settings(&WIDE);
        nav.set_text(0, 0, "Join\n*Noctum Setup 1A2B3C");
        nav.set_text(0, 1, "never shown");
        for input in [
            Input::Press,
            Input::Hold,
            Input::Release,
            Input::Turn(4),
            Input::Press,
            Input::Release,
        ] {
            nav.handle(input);
        }
        page(&nav, |page| {
            let Some(Widget::Text { text, span }) = page.columns[0].map(|c| c.widget) else {
                panic!("not text");
            };
            assert_eq!((text, span), ("Join\n*Noctum Setup 1A2B3C", 2));
            assert!(page.columns[1].is_none());
            assert_eq!(
                page.qr.map(|(column, code)| (column, code.label)),
                Some((2, "Scan"))
            );
        });
    }

    #[test]
    fn a_hidden_button_draws_nothing_and_ignores_its_switch() {
        let mut nav = nav();
        nav.handle(Input::Turn(2));
        assert!(page(&nav, |page| page.toggles[1].is_some()));

        nav.set_visible(SYSTEM.into(), 1, false);
        assert!(page(&nav, |page| page.toggles[1].is_none()));
        assert!(page(&nav, |page| page.columns[1].is_none()));
        push(&mut nav, 1);
        push(&mut nav, 1);
        assert_eq!(changes(&mut nav), []);

        nav.set_visible(SYSTEM.into(), 1, true);
        push(&mut nav, 1);
        push(&mut nav, 1);
        assert_eq!(changes(&mut nav), [change(SYSTEM, 1, 1)]);
    }

    #[test]
    fn a_qr_code_is_taken_only_if_it_fits() {
        let mut nav = nav();
        nav.handle(Input::Turn(2));
        let size = |nav: &Nav| page(nav, |page| page.qr.map(|(_, code)| code.size));
        assert_eq!(size(&nav), Some(0));
        nav.set_qr(SYSTEM.into(), 2, 21, &[0xAA; 56]);
        assert_eq!(size(&nav), Some(21));
        nav.set_qr(SYSTEM.into(), 2, 21, &[0xAA; 10]);
        assert_eq!(size(&nav), Some(0), "too few modules");
        nav.set_qr(SYSTEM.into(), 2, 60, &[0xAA; 500]);
        assert_eq!(size(&nav), Some(0), "too big");
    }

    #[test]
    fn every_page_draws_the_same_in_bands_and_fills_the_screen() {
        let mut nav = nav();
        nav.set_text(SYSTEM.into(), 0, "wlan0\n10.0.0.23");
        // A 25-module checkerboard.
        let modules: Vec<u8> = (0..25 * 25_usize)
            .step_by(8)
            .map(|first| {
                (0..8).fold(0u8, |byte, bit| {
                    let index = first + bit;
                    byte << 1 | u8::from(index < 625 && (index / 25 + index % 25) % 2 == 0)
                })
            })
            .collect();
        nav.set_qr(SYSTEM.into(), 2, 25, &modules);

        for tab in 0..3 {
            let mut buffers = Buffers::default();
            let frame = nav.frame(&mut buffers);
            let whole = pixels(&frame);
            let (bar, body) = whole.split_at(WIDTH * STATUS_BAR_HEIGHT as usize);
            assert!(bar.iter().all(|&pixel| pixel == UNTOUCHED), "tab {tab}");
            assert!(!body.contains(&UNTOUCHED), "tab {tab}");

            for height in [STATUS_BAR_HEIGHT, 7] {
                let mut rows = Vec::new();
                for top in (0..SCREEN_HEIGHT).step_by(height as usize) {
                    let mut band = Band::new(top as i32, height.min(SCREEN_HEIGHT - top));
                    frame.draw(&mut band).unwrap();
                    rows.extend(band.pixels);
                }
                assert!(rows == whole, "tab {tab} at {height} rows");
            }
            nav.handle(Input::Turn(1));
        }
    }
}
