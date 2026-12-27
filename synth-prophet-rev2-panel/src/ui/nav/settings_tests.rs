//! The settings pages as the encoders move through them.

extern crate std;

use std::{string::String, vec::Vec};

use crate::ui::{
    SCREEN_HEIGHT,
    nav::{Action, Buffers, Input, Instrument, testing::Nav},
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
