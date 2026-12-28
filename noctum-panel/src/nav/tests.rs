//! The shell with an instrument that only exists here: a level, a tone, a choice
//! of three models of which one has settings of its own, and a view of a dial.

extern crate std;

use std::{string::String, vec::Vec};

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use noctum_core::{
    control::{ControlMessage, LayerTarget},
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
};

use crate::{
    SCREEN_HEIGHT,
    draw::{
        canvas::{Canvas, Paint},
        theme::ACCENT,
    },
    host::Host,
    mirror::Mirror,
    nav::{
        Action, Buffers, Edit, Input, InstrumentUi, Nav, Panel, Shortcut, ViewId, ViewList,
        column::{Cell, knob},
        format,
        input::Turn,
        page::{self, Control, Page, Pages, page, param, power, special, switch},
        patches::{Bank, ConfirmWords, ProgramList},
        stepped,
        values::Values,
    },
    status::UiStatus,
    testing::{Band, UNTOUCHED, WIDTH, pixels},
    views::{frame::View, status_bar::STATUS_BAR_HEIGHT},
    widgets::{
        COLUMNS,
        column::{Column, Widget},
    },
};

const LEVEL: ParamIndex = ParamIndex(0);
const TONE: ParamIndex = ParamIndex(1);
const MUTE: ParamIndex = ParamIndex(2);
const MODEL: ParamIndex = ParamIndex(3);
#[cfg(feature = "models")]
const DRIVE: ParamIndex = ParamIndex(4);
const MODELS: [&str; 3] = ["Plain", "Driven", "Bare"];
/// The model with settings of its own.
#[cfg(feature = "models")]
const DRIVEN: usize = 1;

static TABLE: ParamTable = ParamTable::new(&[
    spec(0, ParamKind::Continuous(ParamUnit::Amount)),
    spec(1, ParamKind::Continuous(ParamUnit::Bipolar)),
    spec(2, ParamKind::Toggle),
    spec(
        3,
        ParamKind::Choice {
            count: MODELS.len(),
            label: |n| MODELS[n],
        },
    ),
    spec(4, ParamKind::Continuous(ParamUnit::Amount)),
]);

const fn spec(index: u16, kind: ParamKind) -> ParamSpec {
    ParamSpec {
        index: ParamIndex(index),
        key: "",
        label: "",
        group: "",
        kind,
        min: if index == 1 { -1.0 } else { 0.0 },
        max: if let ParamKind::Choice { count, .. } = kind {
            (count - 1) as f32
        } else {
            1.0
        },
        description: "",
        hidden: false,
    }
}

/// Turns the level and the tone at once.
#[derive(Clone, Copy)]
struct Both;

#[derive(Clone, Copy, Debug)]
struct Stripe(f32);

impl Paint for Stripe {
    fn paint<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        canvas.fill(8, 170, (self.0 * 300.0) as i32, 20, ACCENT);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Dial;

const SOUND: Page<Both, ()> = Page {
    keys: [
        switch("Mute", MUTE),
        #[cfg(feature = "models")]
        Some(page::Key::More { label: "More" }),
        #[cfg(not(feature = "models"))]
        None,
        None,
        None,
    ],
    picture: Some(()),
    ..page(
        "SOUND",
        0,
        [
            param("Level", LEVEL),
            param("Tone", TONE),
            page::knob("Model", Control::Named(MODEL, &MODELS)),
            None,
        ],
    )
};
#[cfg(feature = "models")]
const PICK: Page<Both, ()> = Page {
    keys: [
        page::pick("Model", MODEL),
        page::custom("Loud", LEVEL),
        switch("Mute", MUTE),
        None,
    ],
    ..page("PICK", 2, [param("Level", LEVEL), None, None, None])
};
const PAGES: &[Page<Both, ()>] = &[
    SOUND,
    Page {
        keys: [power(MUTE), None, None, None],
        ..page("BOTH", 1, [special("Both", Both), None, None, None])
    },
    #[cfg(feature = "models")]
    PICK,
];
#[cfg(feature = "models")]
const TABS: &[&str] = &["SOUND", "BOTH", "PICK"];
#[cfg(not(feature = "models"))]
const TABS: &[&str] = &["SOUND", "BOTH"];

struct Snapshot {
    level: f32,
    model: usize,
}

#[derive(Default)]
struct Toy {
    /// Where the dial is.
    dial: usize,
    shifted: usize,
}

impl InstrumentUi for Toy {
    type Special = Both;
    type Picture = ();
    type Graph = Stripe;
    type OwnView = Dial;
    type Screen<'a> = Stripe;
    type Room<'a> = ();
    type Snapshot = Snapshot;

    const PAGES: Pages<Both, ()> = Pages {
        pages: PAGES,
        tabs: TABS,
    };
    const PROGRAMS: &'static ProgramList = &ProgramList {
        banks: &[
            Bank {
                filter: "Fixed",
                mark: "F",
                programs: 1,
                read_only: true,
            },
            Bank {
                filter: "Own",
                mark: "O",
                programs: 20,
                read_only: false,
            },
        ],
        all: "All",
        number_x: 20,
        name_x: 50,
        confirm: ConfirmWords {
            title: "Overwrite?",
            detail: "",
        },
    };
    const SHORTCUTS: [Option<Shortcut<Dial>>; COLUMNS] = [
        Shortcut::to(ViewId::Patches),
        Shortcut::to(ViewId::Own(Dial)),
        Some(Shortcut {
            view: ViewId::Parameters,
            tab: Some(1),
        }),
        None,
    ];

    fn views(&self, _settings: bool) -> ViewList<Dial> {
        ViewList::new(
            &["Patches", "Parameters", "Dial"],
            &[ViewId::Patches, ViewId::Parameters, ViewId::Own(Dial)],
        )
    }

    fn sync(&mut self, snapshot: &Snapshot, values: &mut Values) {
        values.load(LEVEL, snapshot.level);
        values.load(MODEL, snapshot.model as f32);
    }

    fn graph(&self, _picture: (), values: &Values) -> Stripe {
        Stripe(values.get(LEVEL))
    }

    fn screen<'a>(
        &'a self,
        _view: Dial,
        _values: &'a Values,
        _cells: &'a mut [Cell; COLUMNS],
        _room: &'a mut (),
    ) -> Stripe {
        Stripe(self.dial as f32 / 10.0)
    }

    fn column<'a>(
        &self,
        _special: Both,
        label: &'static str,
        values: &Values,
        _rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a> {
        knob(cell, label, values.position(LEVEL), false, |text| {
            format::percent(text, values.get(LEVEL));
        })
    }

    fn turn_special(&mut self, _special: Both, turn: Turn, edit: &mut Edit<'_>) {
        edit.values.turn(LEVEL, turn);
        edit.values.turn(TONE, turn);
        edit.actions.push(Action::MidiChannel(1));
    }

    #[cfg(feature = "models")]
    fn more(&self, tab: usize, values: &Values) -> Option<&'static page::Knobs<Both>> {
        const DRIVEN_KNOBS: page::Knobs<Both> = [param("Drive", DRIVE), None, None, None];
        (tab == 0 && values.choice(MODEL) == DRIVEN).then_some(&DRIVEN_KNOBS)
    }

    #[cfg(feature = "models")]
    fn custom_is_on(&self, _id: ParamIndex, values: &Values) -> bool {
        values.get(LEVEL) >= 1.0
    }

    #[cfg(feature = "models")]
    fn push_custom(&mut self, id: ParamIndex, edit: &mut Edit<'_>) {
        edit.values.set(id, 1.0);
    }

    fn turn_view(&mut self, _view: Dial, detents: i8) -> bool {
        self.dial = stepped(self.dial, detents, 11);
        true
    }

    fn turn_value(&mut self, _: Dial, column: usize, turn: Turn, edit: &mut Edit<'_>) -> bool {
        if column == 0 {
            edit.values.turn(TONE, turn);
        }
        column == 0
    }

    fn shifted_turn(&mut self, column: usize, _detents: i8, _edit: &mut Edit<'_>) -> bool {
        self.shifted += usize::from(column == 3);
        column == 3
    }
}

#[test]
fn a_page_is_drawn_and_turned_as_its_data_says() {
    let mut nav = toy();
    assert_eq!(columns(&nav), ["Level 50 %", "Tone 0 %", "Model Plain"]);
    nav.handle(Input::ValueTurn(0, 1));
    nav.handle(Input::ValueTurn(1, 2));
    nav.handle(Input::ValueTurn(2, 1));
    // No knob there.
    nav.handle(Input::ValueTurn(3, 1));
    assert_eq!(sent(&mut nav), [(LEVEL, 0.51), (TONE, 0.02), (MODEL, 1.0)]);
    assert_eq!(columns(&nav), ["Level 51 %", "Tone +2 %", "Model Driven"]);

    assert_eq!(keys(&nav)[0], ("Mute".into(), false));
    push(&mut nav, 0);
    assert_eq!(sent(&mut nav), [(MUTE, 1.0)]);
    assert_eq!(keys(&nav)[0], ("Mute".into(), true));
    // The same switch without a name of its own.
    nav.handle(Input::Turn(1));
    assert_eq!(keys(&nav), [("On".into(), true)]);
}

#[test]
fn a_special_knob_changes_what_it_wants_and_its_actions_go_first() {
    let mut nav = toy();
    nav.handle(Input::Turn(1));
    nav.handle(Input::ValueTurn(0, 1));
    let first = nav.next_action();
    assert!(matches!(first, Some(Action::MidiChannel(1))));
    // The last change comes first.
    assert_eq!(sent(&mut nav), [(TONE, 0.01), (LEVEL, 0.51)]);
}

#[cfg(feature = "models")]
#[test]
fn more_gives_the_page_the_knobs_of_the_model() {
    let mut nav = toy();
    // This model has no settings, so there is no key and its push does nothing.
    assert_eq!(keys(&nav).len(), 1);
    push(&mut nav, 1);
    assert_eq!(columns(&nav).len(), 3);

    nav.handle(Input::ValueTurn(2, 1));
    assert_eq!(keys(&nav)[1], ("More".into(), false));
    push(&mut nav, 1);
    assert_eq!(keys(&nav)[1], ("More".into(), true));
    assert_eq!(columns(&nav), ["Drive 0 %"]);
    sent(&mut nav);
    nav.handle(Input::ValueTurn(0, 5));
    assert_eq!(sent(&mut nav), [(DRIVE, 0.05)]);

    // Another tab and back: the page starts with its own knobs.
    nav.handle(Input::Turn(1));
    nav.handle(Input::Turn(-1));
    assert_eq!(columns(&nav).len(), 3);

    // A program with a model that has none, while it is open.
    push(&mut nav, 1);
    assert_eq!(columns(&nav), ["Drive 5 %"]);
    nav.sync(&Snapshot {
        level: 0.25,
        model: 2,
    });
    assert_eq!(columns(&nav), ["Level 25 %", "Tone 0 %", "Model Bare"]);
    assert_eq!(keys(&nav).len(), 1);
}

#[cfg(feature = "models")]
#[test]
fn more_stays_closed_after_a_model_that_has_none() {
    let program = |model| Snapshot { level: 0.25, model };
    let mut nav = toy();
    nav.sync(&program(DRIVEN));
    push(&mut nav, 1);
    // The next program has the same model.
    nav.sync(&program(DRIVEN));
    assert_eq!(columns(&nav), ["Drive 0 %"]);

    nav.sync(&program(2));
    nav.sync(&program(DRIVEN));
    assert_eq!(columns(&nav).len(), 3);
    assert_eq!(keys(&nav)[1], ("More".into(), false));

    // The model comes back with its own knob, which stays under the hand.
    push(&mut nav, 1);
    nav.sync(&program(2));
    nav.handle(Input::ValueTurn(2, -1));
    assert_eq!(columns(&nav), ["Level 25 %", "Tone 0 %", "Model Driven"]);
}

#[cfg(feature = "models")]
#[test]
fn a_pick_key_opens_a_list_in_which_each_turn_is_chosen_at_once() {
    let mut nav = toy();
    nav.handle(Input::Turn(2));
    push(&mut nav, 0);
    assert!(nav.is_picking());
    assert_eq!(list(&nav), Some((MODELS.len(), 0)));
    nav.handle(Input::Turn(1));
    assert_eq!(sent(&mut nav), [(MODEL, 1.0)]);
    assert_eq!(list(&nav), Some((MODELS.len(), 1)));
    // The knobs and the other keys rest while it is open.
    assert!(!nav.handle(Input::ValueTurn(0, 1)));
    assert!(!push(&mut nav, 2));
    assert_eq!(sent(&mut nav), []);
    // A click closes it, and the next one opens it again.
    click(&mut nav);
    assert!(!nav.is_picking());
    click(&mut nav);
    assert!(nav.is_picking());
    push(&mut nav, 0);
    assert!(!nav.is_picking());
    // Shift and the first encoder step the choice, also with the list open.
    nav.handle(Input::Shift(true));
    nav.handle(Input::ValueTurn(0, 1));
    assert_eq!(sent(&mut nav), [(MODEL, 2.0)]);
    assert!(!nav.is_picking());
    nav.handle(Input::Shift(false));
    // The view menu takes its place.
    click(&mut nav);
    open(&mut nav, 1);
    assert!(!nav.is_picking());
}

#[cfg(feature = "models")]
#[test]
fn a_custom_key_is_carried_out_by_the_instrument() {
    let mut nav = toy();
    nav.handle(Input::Turn(2));
    assert_eq!(keys(&nav)[1], ("Loud".into(), false));
    push(&mut nav, 1);
    assert_eq!(sent(&mut nav), [(LEVEL, 1.0)]);
    assert_eq!(keys(&nav)[1], ("Loud".into(), true));
}

#[test]
fn shortcuts_open_a_view_or_a_page_of_the_parameters() {
    let mut nav = toy();
    nav.handle(Input::Shift(true));
    for (column, view, tab) in [
        (1, ViewId::Own(Dial), 0),
        (2, ViewId::Parameters, 1),
        // There is none: nothing moves.
        (3, ViewId::Parameters, 1),
        (0, ViewId::Patches, 0),
    ] {
        push(&mut nav, column);
        assert_eq!((nav.view(), nav.tab()), (view, tab), "encoder {column}");
    }
}

#[test]
fn an_own_view_gets_its_turns_and_says_whether_it_changed() {
    let mut nav = toy();
    open(&mut nav, 2);
    assert_eq!(nav.view(), ViewId::Own(Dial));
    assert!(nav.handle(Input::Turn(3)));
    assert_eq!(nav.ui().dial, 3);
    assert!(nav.handle(Input::ValueTurn(0, 2)));
    assert_eq!(sent(&mut nav), [(TONE, 0.02)]);
    assert!(!nav.handle(Input::ValueTurn(1, 1)));
    assert!(!push(&mut nav, 0));
}

#[test]
fn a_shifted_turn_goes_to_the_instrument_first() {
    let mut nav = toy();
    nav.handle(Input::Press);
    assert!(nav.handle(Input::ValueTurn(3, 1)));
    assert_eq!(nav.ui().shifted, 1);
    // The chord has used the push: no click, and no menu.
    nav.handle(Input::Hold);
    assert!(!nav.handle(Input::Release));
    assert!(!nav.menu_is_open());
    // One it does not want turns the knob.
    nav.handle(Input::Shift(true));
    nav.handle(Input::ValueTurn(0, 1));
    assert_eq!(sent(&mut nav), [(LEVEL, 0.51)]);
}

#[test]
fn without_a_sequencer_there_is_no_play() {
    let mut nav = toy();
    nav.set_program_actions(true);
    open(&mut nav, 0);
    {
        let mut buffers = Buffers::default();
        let View::Patches(patches) = nav.frame(&mut buffers).view else {
            panic!("the patches should be open");
        };
        assert_eq!(patches.playing, None);
        assert!(!patches.save, "the first bank is read-only");
    }
    assert!(!push(&mut nav, 3));
    assert!(!nav.handle(Input::Transport));
    // Nothing to save over, then something.
    assert!(!push(&mut nav, 1));
    nav.handle(Input::Turn(1));
    assert!(push(&mut nav, 1));
    assert!(nav.is_asking_to_save());
    push(&mut nav, 1);
    let action = nav.next_action();
    assert!(matches!(
        action,
        Some(Action::Save {
            bank: 1,
            program: 0
        })
    ));
}

#[test]
fn the_panel_redraws_what_the_synth_and_the_instrument_change() {
    let mirror = Mirror::new();
    let status = UiStatus::new();
    let mut panel = Panel::new("Toy", 4, Toy::default(), Values::new(&TABLE));
    let draws = |panel: &mut Panel<Toy>| {
        let mut buffers = Buffers::default();
        panel.frame(&mut buffers).is_some()
    };
    assert!(draws(&mut panel));
    panel.sync(&mirror, &status);
    assert!(!draws(&mut panel));

    mirror.write(|slot| {
        *slot = Some(Snapshot {
            level: 0.25,
            model: 0,
        });
    });
    panel.sync(&mirror, &status);
    assert!(draws(&mut panel));

    panel.update(|_| false);
    assert!(!draws(&mut panel));
    panel.update(|_| true);
    assert!(draws(&mut panel));

    let bar = panel.tick(&status).unwrap();
    assert_eq!((bar.layer, bar.quiet_volume), (None, None));
    let mut host = Refusing;
    assert!(!panel.handle(Input::ValueTurn(0, 1), &mut host));
    assert!(panel.handle(Input::Turn(1), &mut host));
}

#[test]
fn every_view_covers_the_screen_and_is_the_same_in_bands() {
    let mut nav = toy();
    for view in 0..3 {
        open(&mut nav, view);
        let mut buffers = Buffers::default();
        let frame = nav.frame(&mut buffers);
        let whole = pixels(|screen| frame.draw(screen));
        let body = &whole[WIDTH * STATUS_BAR_HEIGHT as usize..];
        assert!(!body.contains(&UNTOUCHED), "view {view}");
        let mut rows = Vec::new();
        for top in (0..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize) {
            let mut band = Band::new(top as i32, STATUS_BAR_HEIGHT);
            frame.draw(&mut band).unwrap();
            rows.extend(band.pixels);
        }
        assert!(rows == whole, "view {view}");
    }
}

struct Refusing;

impl Host for Refusing {
    fn control(&mut self, _: ControlMessage) -> bool {
        false
    }

    fn load_program(&mut self, _: u8, _: u8) -> bool {
        false
    }
}

/// Half the level, and the rest at 0.
fn toy() -> Nav<Toy> {
    let mut values = Values::new(&TABLE);
    values.load(LEVEL, 0.5);
    Nav::new(Toy::default(), values)
}

/// Opens the view on row `view` of the menu.
fn open(nav: &mut Nav<Toy>, view: i8) {
    for input in [
        Input::Press,
        Input::Hold,
        Input::Release,
        Input::Turn(-3),
        Input::Turn(view),
        Input::Press,
        Input::Release,
    ] {
        nav.handle(input);
    }
}

#[cfg(feature = "models")]
fn click(nav: &mut Nav<Toy>) {
    nav.handle(Input::Press);
    nav.handle(Input::Release);
}

/// The length of the list over the page, and the row chosen in it.
#[cfg(feature = "models")]
fn list(nav: &Nav<Toy>) -> Option<(usize, usize)> {
    let mut buffers = Buffers::default();
    let menu = nav.frame(&mut buffers).menu;
    menu.map(|menu| (menu.items.len(), menu.selected))
}

fn push(nav: &mut Nav<Toy>, column: usize) -> bool {
    nav.handle(Input::ValuePress(column));
    nav.handle(Input::ValueRelease(column))
}

/// The parameters the synth was asked to set, to the thousandth.
fn sent(nav: &mut Nav<Toy>) -> Vec<(ParamIndex, f32)> {
    core::iter::from_fn(|| nav.next_action())
        .map(|action| match action {
            Action::Control(ControlMessage::SetParam {
                target: LayerTarget::Edit,
                param,
                value,
            }) => (param, (value * 1000.0).round() / 1000.0),
            _ => panic!("only parameters should have been set"),
        })
        .collect()
}

/// The label and value of every column of the page.
fn columns(nav: &Nav<Toy>) -> Vec<String> {
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("the parameters should be open");
    };
    let shown = page.columns.iter().flatten().map(|column| {
        let value = match column.widget {
            Widget::Knob { text, .. } => text,
            Widget::List { options, selected } => options[selected],
            _ => panic!("no page here has another widget"),
        };
        std::format!("{} {value}", column.label)
    });
    shown.collect()
}

fn keys(nav: &Nav<Toy>) -> Vec<(String, bool)> {
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("the parameters should be open");
    };
    let shown = page.toggles.iter().flatten();
    shown.map(|key| (key.label.into(), key.on)).collect()
}
