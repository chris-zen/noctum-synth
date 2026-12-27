//! The pages of settings that a project describes: every kind of item in each of
//! its states, and a random walk over them.

use std::collections::{BTreeSet, VecDeque};

use synth_prophet_rev2_panel::{
    Panel,
    ui::{
        nav::Input,
        settings::{Apply, ItemKind, ItemSpec, PageSpec},
    },
};

use crate::{
    ledger::{Hasher, Ledger, hash_of},
    stage::{Call, ONE_LAYER, Place, Stage, TWO_LAYERS},
    walk::{Random, step_once},
};

const STEPS: usize = 5000;
/// Steps that one line of the walk stands for.
const STRETCH: usize = 250;

const CHOICES: usize = 0;
const VALUES: usize = 1;
const WORDS: usize = 2;
const WIDE_WORDS: usize = 3;
const BUTTONS: usize = 4;
const CODE: usize = 5;

static PAGES: [PageSpec; 6] = [
    PageSpec {
        title: "Choices",
        items: &[
            choice("Output", &["Onboard", "USB"], Apply::Now),
            choice("Input", &["Auto", "Keys", "Pads"], Apply::OnApply),
            choice("Nothing", &[], Apply::OnApply),
            choice("Port", LETTERS, Apply::Now),
        ],
    },
    PageSpec {
        title: "Values",
        items: &[
            value("Switch", &["Off", "On"], Apply::Now),
            value("Channel", LETTERS, Apply::Now),
            value("Waits", &["1", "2", "3"], Apply::OnApply),
        ],
    },
    PageSpec {
        title: "Words",
        items: &[
            info("Address", 1),
            info("State", 1),
            info("", 1),
            info("Last", 4),
        ],
    },
    PageSpec {
        title: "Wide",
        items: &[
            info("Two columns", 2),
            info("Covered", 1),
            info("Two more", 2),
        ],
    },
    PageSpec {
        title: "Buttons",
        items: &[
            button("Reboot", None),
            button("Shutdown", Some("The synth stops playing.")),
            choice("Waits", &["This", "That"], Apply::OnApply),
            button("Forget", Some("Really?")),
        ],
    },
    PageSpec {
        title: "Code",
        items: &[
            info("Join", 1),
            ItemSpec {
                label: "Scan",
                kind: ItemKind::Qr,
            },
        ],
    },
];
const LETTERS: &[&str] = &[
    "Aa", "Bb", "Cc", "Dd", "Ee", "Ff", "Gg", "Hh", "Ii", "Jj", "Kk", "Ll", "Mm",
];

#[test]
fn settings_are_drawn_and_walked_as_recorded() {
    let mut ledger = Ledger::open("settings.txt");
    screens(&mut ledger);
    menus(&mut ledger);
    walk(&mut ledger);
    ledger.close();
}

fn screens(ledger: &mut Ledger) {
    for (page, spec) in PAGES.iter().enumerate() {
        let mut stage = open_on(page);
        shot(ledger, format!("page/{}/new", spec.title), &mut stage);
        fill(&mut stage.panel);
        shot(ledger, format!("page/{}/filled", spec.title), &mut stage);
        for column in 0..4 {
            let name = format!("page/{}/{column}", spec.title);
            let mut stage = open_on(page);
            fill(&mut stage.panel);
            stage.input([Input::ValueTurn(column, 1)]);
            shot(ledger, format!("{name}/turned"), &mut stage);
            stage.input([Input::ValueTurn(column, 100)]);
            shot(ledger, format!("{name}/last"), &mut stage);
            stage.push(column);
            shot(ledger, format!("{name}/pushed"), &mut stage);
            let mut stage = open_on(page);
            fill(&mut stage.panel);
            stage.panel.set_visible(page, column, false);
            shot(ledger, format!("{name}/hidden"), &mut stage);
        }
    }
    let mut stage = open_on(CHOICES);
    stage
        .panel
        .set_choices(CHOICES, 3, &["Only", "Two that is cut off here"]);
    stage.panel.set_active(CHOICES, 3, 1);
    shot(ledger, "choice/replaced".into(), &mut stage);
    for active in [0, 3, 4, 8, 12] {
        let mut stage = open_on(CHOICES);
        stage.panel.set_active(CHOICES, 3, active);
        shot(ledger, format!("choice/active-{active:02}"), &mut stage);
    }
    for size in [1, 21, 33, 49] {
        let mut stage = open_on(CODE);
        stage.panel.set_qr(CODE, 1, size, &modules(size));
        shot(ledger, format!("code/size-{size}"), &mut stage);
    }
}

fn menus(ledger: &mut Ledger) {
    for (name, instrument) in [("one", ONE_LAYER), ("two", TWO_LAYERS)] {
        let panel = Panel::new("SET", instrument).with_settings(&PAGES);
        let mut stage = Stage::with(panel, instrument);
        stage.open_menu();
        shot(ledger, format!("menu/{name}/parameters"), &mut stage);
        stage.input([Input::Turn(9)]);
        shot(ledger, format!("menu/{name}/settings"), &mut stage);
    }
}

fn walk(ledger: &mut Ledger) {
    let mut stage = open_on(0);
    let mut random = Random(99);
    let mut inputs = VecDeque::new();
    let mut hasher = Hasher::new();
    let mut picture = Vec::new();
    let mut settings = BTreeSet::new();
    for step in 1..=STEPS {
        if random.one_in(5) {
            project_acts(&mut stage.panel, &mut random);
        }
        if inputs.is_empty() && random.one_in(2) {
            visit(&mut random, &mut inputs);
        }
        step_once(
            &mut stage,
            &mut random,
            &mut inputs,
            &mut hasher,
            &mut picture,
        );
        for call in stage.host.calls.drain(..) {
            if let Call::Setting(change) = call {
                settings.insert((change.page, change.item));
            }
            hasher.write(format!("{call:?}").as_bytes());
        }
        if step % STRETCH == 0 {
            let first = step - STRETCH;
            ledger.check(format!("walk/from-{first:04}"), hasher.finish(), &picture);
            hasher = Hasher::new();
        }
    }
    // Every choice that has options and every button.
    let every = [
        (CHOICES, 0),
        (CHOICES, 1),
        (CHOICES, 3),
        (VALUES, 0),
        (VALUES, 1),
        (VALUES, 2),
        (BUTTONS, 0),
        (BUTTONS, 1),
        (BUTTONS, 2),
        (BUTTONS, 3),
    ];
    let every = every.map(|(page, item)| (page as u8, item));
    assert_eq!(settings, BTreeSet::from(every));
}

/// Goes to some page and does something there: the walk by itself soon leaves
/// the settings.
fn visit(random: &mut Random, inputs: &mut VecDeque<Input>) {
    let column = random.below(4);
    inputs.extend([
        Input::Press,
        Input::Hold,
        Input::Release,
        Input::Turn(9),
        Input::Press,
        Input::Release,
        Input::Turn(-9),
        Input::Turn(random.below(PAGES.len()) as i8),
        Input::ValueTurn(column, random.detents()),
        Input::ValuePress(column),
        Input::ValueRelease(column),
    ]);
    // The answer to a button, or Apply, or neither.
    for column in [1, 3] {
        if random.one_in(2) {
            inputs.extend([Input::ValuePress(column), Input::ValueRelease(column)]);
        }
    }
}

/// What a project tells the panel, now and then out of range.
fn project_acts(panel: &mut Panel, random: &mut Random) {
    let (page, item) = (random.below(7), random.below(5));
    match random.below(12) {
        0 => {
            // Never fewer than two, so that there is always one to choose.
            let count = 2 + random.below(24);
            let names: Vec<String> = (0..count).map(|n| format!("Choice number {n}")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            // The one without options stays without.
            if (page, item) != (CHOICES, 2) {
                panel.set_choices(page, item, &names);
            }
        }
        1..=4 => panel.set_active(page, item, random.below(24)),
        5 => panel.set_visible(page, item, false),
        6..=8 => panel.set_visible(page, item, true),
        9 | 10 => {
            let text = ["", "one", "*bold", "a\n*b\nc", "1\n2\n3\n4\n5\n6\n7\n8\n9"];
            let item = [(WORDS, item), (WIDE_WORDS, item), (CODE, 0)][random.below(3)];
            panel.set_text(item.0, item.1, text[random.below(text.len())]);
        }
        _ => {
            let size = [0, 21, 25, 49, 60][random.below(5)];
            panel.set_qr(CODE, 1, size, &modules(size));
        }
    }
}

fn open_on(page: usize) -> Stage {
    let panel = Panel::new("SET", TWO_LAYERS).with_settings(&PAGES);
    let mut stage = Stage::with(panel, TWO_LAYERS);
    stage.open(Place::Settings);
    stage.tab(page);
    stage
}

/// Gives every item something to show.
fn fill(panel: &mut Panel) {
    panel.set_active(CHOICES, 0, 1);
    panel.set_active(CHOICES, 3, 7);
    panel.set_active(VALUES, 1, 9);
    panel.set_text(WORDS, 0, "wlan0\n*10.0.0.23");
    panel.set_text(WORDS, 1, "1\n2\n3\n4\n5\n6\n7\n8\n9");
    panel.set_text(WORDS, 2, &"long ".repeat(40));
    panel.set_text(WIDE_WORDS, 0, "Join\n*Setup 1A2B3C\nthen scan");
    panel.set_text(WIDE_WORDS, 1, "never shown");
    panel.set_text(CODE, 0, "*Setup");
    panel.set_qr(CODE, 1, 25, &modules(25));
}

/// A pattern of `size` modules a side.
fn modules(size: usize) -> Vec<u8> {
    let mut bytes = vec![0; (size * size).div_ceil(8)];
    for index in 0..size * size {
        let (row, column) = (index / size, index % size);
        if (row * column + row / 3 + column / 2) % 3 == 0 {
            bytes[index / 8] |= 0x80 >> (index % 8);
        }
    }
    bytes
}

fn shot(ledger: &mut Ledger, name: String, stage: &mut Stage) {
    let picture = stage.picture();
    ledger.check(name, hash_of(&picture), &picture);
}

const fn choice(label: &'static str, options: &'static [&'static str], apply: Apply) -> ItemSpec {
    ItemSpec {
        label,
        kind: ItemKind::Choice { options, apply },
    }
}

const fn value(label: &'static str, options: &'static [&'static str], apply: Apply) -> ItemSpec {
    ItemSpec {
        label,
        kind: ItemKind::Value { options, apply },
    }
}

const fn info(label: &'static str, span: u8) -> ItemSpec {
    ItemSpec {
        label,
        kind: ItemKind::Info { span },
    }
}

const fn button(button: &'static str, confirm: Option<&'static str>) -> ItemSpec {
    ItemSpec {
        label: button,
        kind: ItemKind::Action { button, confirm },
    }
}
