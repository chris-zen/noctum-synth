//! Every screen with example values, for the tests to draw.

use crate::ui::{
    draw::waveform::Waveform,
    nav::names::{DESTINATIONS, GATED_MODES},
    views::{
        frame::{Frame, View},
        layers::{LayerMode, LayerSide, Layers},
        menu::Menu,
        modulation::{Modulation, RouteRow},
        parameters::{Graph, Parameters},
        patches::{Mark, PatchRow, Patches},
        sequencer::{Lane, STEP_COUNT, Sequencer, Step},
    },
    widgets::{
        COLUMNS,
        column::{Column, Widget},
        switch::Toggle,
    },
};

pub struct Example {
    pub name: &'static str,
    pub frame: Frame<'static>,
}

pub static EXAMPLES: [Example; 21] = [
    example(
        "patches",
        View::Patches(Patches {
            bank: None,
            rows: &PATCH_ROWS,
            cursor: 2,
            total: 1024,
            actions: false,
            playing: false,
            confirm: None,
        }),
    ),
    example(
        "layers",
        View::Layers(Layers {
            mode: LayerMode::Split,
            edit: LayerSide::A,
            split: 60,
        }),
    ),
    example(
        "parameters-osc1",
        page(0, OSC1, OSC1_TOGGLES, Some(OSC1_GRAPH)),
    ),
    example(
        "parameters-osc-all",
        page(
            2,
            [
                knob("Sub", 0.25, "25 %"),
                knob("Noise", 0.0, "0 %"),
                knob("Mix", 0.5, "50 %"),
                knob("Slop", 0.1, "10 %"),
            ],
            [None; COLUMNS],
            None,
        ),
    ),
    example(
        "parameters-unison",
        page(
            3,
            [
                Some(Column {
                    label: "Voices",
                    widget: Widget::Value {
                        text: "4",
                        selected: 3,
                        count: 7,
                    },
                }),
                knob("Detune", 0.3, "5 ct"),
                list("Key Mode", &KEY_MODES, 2),
                None,
            ],
            [toggle("Off", false), None, None, None],
            None,
        ),
    ),
    example(
        "parameters-glide",
        page(
            4,
            [
                list("Mode", &GLIDE_MODES, 0),
                knob("Rate 1", 0.55, "179 ms"),
                knob("Rate 2", 0.55, "179 ms"),
                knob("Rate 1+2", 0.55, "179 ms"),
            ],
            [toggle("On", true), None, None, None],
            None,
        ),
    ),
    example(
        "parameters-filter",
        page(
            5,
            [
                knob("Cutoff", 0.58, "1.1 kHz"),
                knob("Reso", 0.3, "30 %"),
                bipolar("Env Amt", 0.7, "+40 %"),
                knob("Key Trk", 0.25, "0.50x"),
            ],
            [toggle("4-Pole", true), None, None, None],
            Some(Graph::Filter {
                cutoff: 0.58,
                resonance: 0.3,
                four_pole: true,
            }),
        ),
    ),
    example(
        "parameters-amp",
        page(
            8,
            [
                knob("Level", 0.8, "80 %"),
                knob("Velocity", 0.5, "50 %"),
                knob("Env Amt", 1.0, "100 %"),
                knob("Env Delay", 0.0, "0 ms"),
            ],
            [None; COLUMNS],
            None,
        ),
    ),
    example(
        "parameters-amp-env",
        page(
            10,
            [
                knob("Attack", 0.1, "100 ms"),
                knob("Decay", 0.35, "1.2 s"),
                knob("Sustain", 0.8, "80 %"),
                knob("Release", 0.3, "900 ms"),
            ],
            [None; COLUMNS],
            Some(Graph::Envelope {
                attack: 0.1,
                decay: 0.35,
                sustain: 0.8,
                release: 0.3,
            }),
        ),
    ),
    example(
        "parameters-env3",
        page(
            11,
            [
                list("Dest", &DESTINATIONS, 10),
                bipolar("Amount", 0.7, "+40 %"),
                knob("Velocity", 0.0, "0 %"),
                knob("Delay", 0.0, "0 ms"),
            ],
            [toggle("Loop", false), None, None, None],
            None,
        ),
    ),
    example(
        "parameters-lfo1-free",
        page(
            13,
            lfo(knob("Rate", 0.4, "0.37 Hz")),
            lfo_toggles(false),
            LFO_GRAPH,
        ),
    ),
    example(
        "parameters-lfo1-synced",
        page(
            13,
            lfo(list("Rate", &SYNC_STEPS, 6)),
            lfo_toggles(true),
            LFO_GRAPH,
        ),
    ),
    example(
        "parameters-fx-reverb",
        page(
            17,
            [
                list("Type", &EFFECTS, 9),
                knob("Mix", 0.35, "35 %"),
                knob("Time", 0.6, "2.1 s"),
                knob("Color", 0.45, "2.0 kHz"),
            ],
            [toggle("On", true), None, None, None],
            None,
        ),
    ),
    example(
        "parameters-fx-delay",
        page(
            17,
            [
                list("Type", &EFFECTS, 1),
                knob("Mix", 0.35, "35 %"),
                knob("Delay", 0.6, "1/8 Dot"),
                knob("Feedback", 0.45, "38 %"),
            ],
            [toggle("On", true), toggle("Clk Sync", true), None, None],
            None,
        ),
    ),
    example(
        "parameters-misc",
        page(
            19,
            [
                knob("Bend", 0.17, "2 st"),
                Some(Column {
                    label: "MIDI Ch",
                    widget: Widget::Value {
                        text: "Omni",
                        selected: 0,
                        count: 17,
                    },
                }),
                knob("Master", 1.0, "0.0 dB"),
                None,
            ],
            [None; COLUMNS],
            None,
        ),
    ),
    example(
        "sequencer-gated-overview",
        View::Sequencer(Sequencer::Overview {
            columns: [
                TEMPO,
                DIVISION,
                column("Type", &SEQUENCER_TYPES, 0),
                column("Mode", &GATED_MODES, 0),
            ],
            lanes: [
                lane("Filter Cutoff", true, TRACK_1),
                lane("Osc 1 Freq", true, TRACK_2),
                lane("Filter Reso", true, TRACK_3),
                lane("Off", false, [Step::Reset; STEP_COUNT]),
            ],
            length: 16,
        }),
    ),
    example(
        "sequencer-track-1",
        track(
            0,
            TRACK_1,
            4,
            [
                column("Dest", &DESTINATIONS, 10),
                value("Step", 4.0 / 15.0, "5"),
                value("Value", 0.8, "100"),
                value("Length", 1.0, "16"),
            ],
        ),
    ),
    example(
        "sequencer-track-3",
        track(
            2,
            TRACK_3,
            8,
            [
                column("Dest", &DESTINATIONS, 11),
                value("Step", 8.0 / 15.0, "9"),
                value("Value", 0.0, "Reset"),
                value("Length", 1.0, "16"),
            ],
        ),
    ),
    example(
        "sequencer-polyphonic",
        View::Sequencer(Sequencer::Polyphonic {
            columns: [
                TEMPO,
                DIVISION,
                column("Type", &SEQUENCER_TYPES, 1),
                value("Step", 4.0 / 15.0, "5"),
            ],
            notes: [
                &[54],
                &[61],
                &[],
                &[57],
                &[70, 46],
                &[52],
                &[64, 44],
                &[],
                &[58],
                &[67, 45],
                &[],
                &[63, 44],
                &[73, 47],
                &[55],
                &[60],
                &[],
            ],
            position: 4,
            playing: true,
            recording: false,
        }),
    ),
    example(
        "mod-matrix",
        View::Modulation(Modulation {
            rows: &ROUTE_ROWS,
            top: 0,
            cursor: 1,
            total: 13,
        }),
    ),
    Example {
        name: "view-menu",
        frame: Frame {
            view: page(0, OSC1, OSC1_TOGGLES, Some(OSC1_GRAPH)),
            menu: Some(Menu {
                items: &["Patches", "Layers", "Parameters", "Mod Matrix", "Sequencer"],
                selected: 2,
            }),
        },
    },
];

const TABS: [&str; 20] = [
    "OSC1", "OSC2", "OSC ALL", "UNISON", "GLIDE", "FILTER", "FILTER+", "FILT ENV", "AMP", "AMP+",
    "AMP ENV", "ENV3", "ENV3+", "LFO1", "LFO2", "LFO3", "LFO4", "FX", "ARP", "MISC",
];

const OSC1: [Option<Column<'static>>; COLUMNS] = [
    knob("Freq", 0.2, "24"),
    bipolar("Fine", 0.5, "0 ct"),
    Some(Column {
        label: "Shape",
        widget: Widget::Shape {
            wave: Waveform::Saw,
            name: "Saw",
            selected: 0,
            count: 4,
        },
    }),
    knob("Shape Mod", 0.5, "50 %"),
];
const OSC1_TOGGLES: [Option<Toggle<'static>>; COLUMNS] = [
    toggle("On", true),
    toggle("Key", true),
    toggle("Reset", false),
    toggle("Sync", false),
];
const OSC1_GRAPH: Graph = Graph::Oscillator {
    wave: Waveform::Saw,
    duty: 0.5,
    on: true,
};
const LFO_GRAPH: Option<Graph> = Some(Graph::Lfo {
    wave: Waveform::Triangle,
});

const PATCH_ROWS: [PatchRow<'static>; 10] = [
    patch(1, "LosVangelis2041", true),
    patch(2, "Warm Pad", false),
    patch(3, "Brass Stab", false),
    patch(4, "Sync Lead", false),
    patch(5, "Soft Keys", false),
    patch(6, "Sub Bass", false),
    patch(7, "Glass Bells", false),
    patch(8, "Slow Strings", false),
    patch(9, "Init Patch", false),
    patch(10, "Wobble", false),
];

const ROUTE_ROWS: [RouteRow<'static>; 10] = [
    route(Some(1), "LFO 1", DESTINATIONS[10], 0.64, "+64 %", true),
    route(Some(2), "Env 3", DESTINATIONS[1], -0.12, "-12 %", true),
    route(Some(3), "Off", DESTINATIONS[0], 0.0, "0 %", false),
    route(Some(4), "Exp Pedal", DESTINATIONS[40], 1.0, "+100 %", true),
    route(Some(5), "Note Num", DESTINATIONS[9], -1.0, "-100 %", false),
    route(Some(6), "Off", DESTINATIONS[0], 0.0, "0 %", false),
    route(Some(7), "Off", DESTINATIONS[0], 0.0, "0 %", false),
    route(Some(8), "Off", DESTINATIONS[0], 0.0, "0 %", false),
    route(None, "Mod Wheel", DESTINATIONS[20], 0.5, "+50 %", true),
    route(None, "Pressure", DESTINATIONS[0], 0.0, "0 %", false),
];

const VOICES: [&str; 7] = [
    "1 Voice", "2 Voices", "3 Voices", "4 Voices", "5 Voices", "6 Voices", "Chord",
];
const KEY_MODES: [&str; 6] = [
    "Low Note",
    "Low / Retrig",
    "High Note",
    "High / Retrig",
    "Last Note",
    "Last / Retrig",
];
const GLIDE_MODES: [&str; 4] = [
    "Fixed Rate",
    "Fixed Rate Auto",
    "Fixed Time",
    "Fixed Time Auto",
];
const EFFECTS: [&str; 13] = [
    "Delay Mono",
    "DDL Stereo",
    "BBD",
    "Chorus",
    "Phaser High",
    "Phaser Low",
    "Phaser Mst",
    "Flanger 1",
    "Flanger 2",
    "Reverb",
    "Ring Mod",
    "Distortion",
    "HP Filter",
];
const CHANNELS: [&str; 17] = [
    "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
const SYNC_STEPS: [&str; 16] = [
    "32 Steps",
    "16 Steps",
    "8 Steps",
    "6 Steps",
    "4 Steps",
    "3 Steps",
    "2 Steps",
    "1.5 Steps",
    "1 Step",
    "2/3 Step",
    "1/2 Step",
    "1/3 Step",
    "1/4 Step",
    "1/6 Step",
    "1/8 Step",
    "1/16 Step",
];
const DIVISIONS: [&str; 13] = [
    "1/2",
    "1/4",
    "1/8",
    "1/8 Half",
    "1/8 Swing",
    "1/8 Trip",
    "1/16",
    "1/16 Half",
    "1/16 Swing",
    "1/16 Trip",
    "1/32",
    "1/32 Trip",
    "1/64 Trip",
];
const SEQUENCER_TYPES: [&str; 2] = ["Gated", "Polyphonic"];

const TEMPO: Column<'static> = value("BPM", 90.0 / 220.0, "120");
const DIVISION: Column<'static> = column("Division", &DIVISIONS, 6);
const TRACK_1: [Step; STEP_COUNT] = steps([
    40, 70, 30, 55, 100, 127, 80, 20, 60, 90, 35, 75, 110, 50, 65, 25,
]);
const TRACK_2: [Step; STEP_COUNT] = steps([
    24, 24, 48, 24, 36, 24, 60, 24, 24, 48, 24, 36, 72, 24, 48, 36,
]);
const TRACK_3: [Step; STEP_COUNT] = steps([
    90, 40, 70, 40, 90, 40, 70, 40, 126, 126, 126, 126, 126, 126, 126, 126,
]);

const fn example(name: &'static str, view: View<'static>) -> Example {
    Example {
        name,
        frame: Frame { view, menu: None },
    }
}

const fn page(
    tab: usize,
    columns: [Option<Column<'static>>; COLUMNS],
    toggles: [Option<Toggle<'static>>; COLUMNS],
    graph: Option<Graph>,
) -> View<'static> {
    View::Parameters(Parameters {
        tabs: &TABS,
        tab,
        columns,
        toggles,
        graph,
    })
}

const fn value(label: &'static str, value: f32, text: &'static str) -> Column<'static> {
    Column {
        label,
        widget: Widget::Knob {
            value,
            bipolar: false,
            text,
        },
    }
}

const fn column(
    label: &'static str,
    options: &'static [&'static str],
    selected: usize,
) -> Column<'static> {
    Column {
        label,
        widget: Widget::List { options, selected },
    }
}

const fn knob(label: &'static str, level: f32, text: &'static str) -> Option<Column<'static>> {
    Some(value(label, level, text))
}

const fn bipolar(label: &'static str, value: f32, text: &'static str) -> Option<Column<'static>> {
    Some(Column {
        label,
        widget: Widget::Knob {
            value,
            bipolar: true,
            text,
        },
    })
}

const fn list(
    label: &'static str,
    options: &'static [&'static str],
    selected: usize,
) -> Option<Column<'static>> {
    Some(column(label, options, selected))
}

const fn toggle(label: &'static str, on: bool) -> Option<Toggle<'static>> {
    Some(Toggle { label, on })
}

const fn lfo(rate: Option<Column<'static>>) -> [Option<Column<'static>>; COLUMNS] {
    [
        list("Dest", &DESTINATIONS, 10),
        Some(Column {
            label: "Shape",
            widget: Widget::Shape {
                wave: Waveform::Triangle,
                name: "Triangle",
                selected: 0,
                count: 5,
            },
        }),
        rate,
        knob("Amount", 0.3, "30 %"),
    ]
}

const fn lfo_toggles(synced: bool) -> [Option<Toggle<'static>>; COLUMNS] {
    [
        toggle("Clk Sync", synced),
        toggle("Key Sync", false),
        None,
        None,
    ]
}

const fn route(
    number: Option<u8>,
    source: &'static str,
    destination: &'static str,
    amount: f32,
    text: &'static str,
    enabled: bool,
) -> RouteRow<'static> {
    RouteRow {
        number,
        source,
        destination,
        amount,
        text,
        enabled,
    }
}

const fn patch(program: u8, name: &'static str, loaded: bool) -> PatchRow<'static> {
    PatchRow {
        bank: 1,
        program,
        name,
        mark: if loaded { Some(Mark::Loaded) } else { None },
    }
}

const fn lane(destination: &'static str, used: bool, steps: [Step; STEP_COUNT]) -> Lane<'static> {
    Lane {
        destination,
        used,
        steps,
        position: 4,
    }
}

const fn track(
    track: usize,
    steps: [Step; STEP_COUNT],
    position: usize,
    columns: [Column<'static>; COLUMNS],
) -> View<'static> {
    View::Sequencer(Sequencer::Track {
        track,
        columns,
        steps,
        position,
        playing: None,
        length: 16,
    })
}

/// Steps as the synth stores them: 126 resets and 127 rests.
const fn steps(stored: [u8; STEP_COUNT]) -> [Step; STEP_COUNT] {
    let mut steps = [Step::Rest; STEP_COUNT];
    let mut index = 0;
    while index < STEP_COUNT {
        steps[index] = match stored[index] {
            126 => Step::Reset,
            127 => Step::Rest,
            value => Step::Value(value),
        };
        index += 1;
    }
    steps
}
