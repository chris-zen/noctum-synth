//! The factory kits: kits that come with the instrument, each with two patterns that show
//! it off, for a host to put in its library's read-only factory folder.

use noctum_core::{
    sequencer::{
        NoteStep, NoteValue, ParamSettings, ParamStep, ParamTarget, Pattern, PatternBank,
        PatternLoop, PatternName, PatternRow, Percent, Rate, RateFeel, RowSettings, Swing,
    },
    tempo::DelaySync,
};

use crate::{
    kit::{DelaySettings, Kit, ReverbSettings, VOICES, VoiceSettings},
    model::{Knobs, Model},
    param::{KitParam, ParamId, VoiceParam, pattern_target_index},
    program::{Program, drum_pattern},
    sound::FACTORY_SOUNDS,
};

/// A kit that comes with the instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FactoryKit {
    pub name: &'static str,
    pub kit: Kit,
    /// Swing of all rows, in percent; 50 is none.
    swing: u8,
    patterns: [Beat; 2],
}

impl FactoryKit {
    /// The kit with its patterns, as a library keeps it. The parameter rows need the
    /// `large-patterns` feature: without it there is no room for them.
    pub fn program(&self) -> Program {
        let names = ["Main", "Variation"];
        let patterns = self.patterns.iter().zip(names);
        let patterns = patterns.map(|(beat, name)| beat.pattern(name, self.swing));
        Program {
            kit: self.kit,
            patterns: PatternBank::from_patterns(patterns, 0),
        }
    }
}

/// A pattern as it is written here: a line for each voice.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Beat {
    lines: [Line; VOICES],
    moves: &'static [Move],
}

impl Beat {
    fn pattern(&self, name: &str, swing: u8) -> Pattern {
        let mut pattern = drum_pattern();
        pattern.name = PatternName::new(name);
        for (row, line) in pattern.rows.iter_mut().zip(&self.lines) {
            line.write(row);
            row.settings.swing = Swing::from_percent(f32::from(swing));
        }
        let longest = self.lines.iter().map(|line| line.steps.len()).max();
        pattern.repeat = PatternLoop {
            length: longest.unwrap_or(16) as u16,
            restart_rows: false,
        };
        for row in self.moves.iter().filter_map(Move::row) {
            // Small builds have no room for it.
            let _ = pattern.rows.push(row);
        }
        pattern
    }
}

/// The steps of a voice, a character for a sixteenth note: `X`, `x`, `o` and `-` from
/// hard to soft, `r` for a roll of three, and any other for none.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    steps: &'static str,
    /// Semitones from the Tune of the voice, for one hit after the other, again and again.
    pitches: &'static [i8],
}

impl Line {
    fn write(&self, row: &mut PatternRow) {
        row.settings.step_count = self.steps.len() as u8;
        let mut pitches = self.pitches.iter().copied().cycle();
        for (step, character) in row.note_steps_mut().iter_mut().zip(self.steps.bytes()) {
            let velocity = match character {
                b'X' => 127,
                b'x' | b'r' => 91,
                b'o' => 57,
                b'-' => 32,
                _ => continue,
            };
            let is_roll = character == b'r';
            *step = NoteStep {
                on: true,
                velocity,
                pitch: pitches.next().unwrap_or(0),
                repeats: if is_roll { 3 } else { 1 },
                ramp: if is_roll { 40 } else { 0 },
                ..NoteStep::default()
            };
        }
    }
}

/// A parameter that moves from step to step, each a value in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Move {
    target: ParamId,
    amount: i8,
    every: NoteValue,
    values: &'static [i8],
}

impl Move {
    fn row(&self) -> Option<PatternRow> {
        let mut row = PatternRow::new(RowSettings {
            step_count: self.values.len() as u8,
            rate: Rate::new(self.every, RateFeel::Straight),
            ..RowSettings::for_param(ParamSettings {
                target: ParamTarget::Destination(pattern_target_index(self.target)?),
                amount: Percent::from_percent(f32::from(self.amount)),
                glide: Percent::ZERO,
            })
        });
        for (step, value) in row.param_steps_mut().iter_mut().zip(self.values) {
            *step = ParamStep {
                on: true,
                value: Percent::from_percent(f32::from(*value)),
                ..ParamStep::default()
            };
        }
        Some(row)
    }
}

const fn line(steps: &'static str) -> Line {
    Line {
        steps,
        pitches: &[],
    }
}

const fn tuned(steps: &'static str, pitches: &'static [i8]) -> Line {
    Line { steps, pitches }
}

/// A sound of [`FACTORY_SOUNDS`], from 0 for the first of its model.
const fn sound(model: Model, sound: usize, level: f32, pan: f32) -> VoiceSettings {
    VoiceSettings {
        knobs: FACTORY_SOUNDS[3 * model as usize + sound].knobs,
        level,
        pan,
        ..VoiceSettings::new(model)
    }
}

/// How much goes to the delay and to the reverb.
const fn sends(delay: f32, reverb: f32, voice: VoiceSettings) -> VoiceSettings {
    VoiceSettings {
        delay,
        reverb,
        ..voice
    }
}

const fn on_note(note: u8, voice: VoiceSettings) -> VoiceSettings {
    VoiceSettings { note, ..voice }
}

/// Cut off by the others of the first choke group.
const fn choked(voice: VoiceSettings) -> VoiceSettings {
    VoiceSettings { choke: 1, ..voice }
}

const fn tune(tune: f32, voice: VoiceSettings) -> VoiceSettings {
    VoiceSettings {
        knobs: Knobs {
            tune,
            ..voice.knobs
        },
        ..voice
    }
}

const fn decay(decay: f32, voice: VoiceSettings) -> VoiceSettings {
    VoiceSettings {
        knobs: Knobs {
            decay,
            ..voice.knobs
        },
        ..voice
    }
}

const fn driven(drive: f32, voice: VoiceSettings) -> VoiceSettings {
    VoiceSettings { drive, ..voice }
}

const fn delay(sync: DelaySync, feedback: f32, tone: f32) -> DelaySettings {
    DelaySettings {
        sync,
        feedback,
        tone,
        ..DelaySettings::DEFAULT
    }
}

const fn reverb(decay: f32, tone: f32) -> ReverbSettings {
    ReverbSettings { decay, tone }
}

const fn of_voice(voice: u8, param: VoiceParam) -> ParamId {
    ParamId::Voice(voice, param)
}

/// Every factory kit.
pub static FACTORY_KITS: [FactoryKit; 8] = [
    FactoryKit {
        name: "Club",
        kit: Kit {
            bpm: 124.0,
            drive: 0.10,
            level: 0.90,
            coupling: 0.0,
            delay: delay(DelaySync::EighthDotted, 0.45, 0.50),
            reverb: reverb(0.35, 0.55),
            voices: [
                sound(Model::Kick, 0, 0.51, 0.0),
                sends(0.0, 0.25, sound(Model::Clap, 0, 0.74, 0.05)),
                sends(0.0, 0.40, sound(Model::Snare, 2, 0.51, -0.10)),
                choked(sound(Model::Hat, 0, 0.55, -0.25)),
                on_note(
                    46,
                    choked(sends(0.0, 0.08, sound(Model::Hat, 1, 0.32, -0.25))),
                ),
                sound(Model::Grains, 0, 0.34, 0.45),
                sends(0.40, 0.15, sound(Model::Bell, 0, 0.34, 0.35)),
                sends(0.20, 0.20, sound(Model::Tom, 1, 0.28, -0.45)),
            ],
        },
        swing: 54,
        patterns: [
            Beat {
                lines: [
                    line("X...X...X...X..."),
                    line("....X.......X..-"),
                    line("..............................o."),
                    line("x.-.x.-.x.-.x.-o"),
                    line("..x...x...x...x."),
                    line("o-x-o-x-o-x-o-x-"),
                    line("...x..o......x.."),
                    tuned("......x..o....x.", &[0, 5, -2]),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X...X...X...X.o.X...X...X...X..x"),
                    line("....X.......X..-....X.......X.oX"),
                    line("..o....-..o.....-.....o....-..r."),
                    line("xo-ox.-ox.-ox.-o"),
                    line("..x...x...x...x."),
                    line("oox-oox-oox-ooxo"),
                    tuned("...x..o...x..x..", &[0, 0, 3, -4]),
                    tuned("..x...x.ox....xo", &[0, 5, -2, 7]),
                ],
                moves: &[Move {
                    target: of_voice(4, VoiceParam::Decay),
                    amount: 40,
                    every: NoteValue::Quarter,
                    values: &[0, -50, 20, 60],
                }],
            },
        ],
    },
    FactoryKit {
        name: "Long Eight",
        kit: Kit {
            bpm: 140.0,
            drive: 0.15,
            level: 0.80,
            coupling: 0.0,
            delay: delay(DelaySync::EighthTriplet, 0.35, 0.45),
            reverb: reverb(0.45, 0.45),
            voices: [
                sound(Model::Kick, 1, 0.54, 0.0),
                sends(0.0, 0.20, sound(Model::Clap, 0, 0.91, 0.0)),
                sends(0.0, 0.15, sound(Model::Snare, 0, 0.89, -0.05)),
                choked(sound(Model::Hat, 0, 0.40, 0.20)),
                on_note(46, choked(sound(Model::Hat, 1, 0.31, 0.20))),
                sends(0.25, 0.10, sound(Model::Bell, 0, 0.32, -0.35)),
                on_note(75, sends(0.45, 0.20, sound(Model::Bell, 1, 0.37, 0.50))),
                sends(0.0, 0.25, sound(Model::Tom, 0, 0.37, -0.30)),
            ],
        },
        swing: 50,
        patterns: [
            Beat {
                lines: [
                    line("X......x..x.....X.....x...x....."),
                    line("........X...............X......."),
                    line("...............-..............ox"),
                    line("x.x.x.rox.x.x.x.x.x.xxx.x.r.x.xo"),
                    line("..............................x."),
                    line("..................x..x.........."),
                    line("...x......x........x......x....."),
                    line("................................"),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    tuned("X..x....x.x...X.X......x..X..x..", &[0, 0, 0, 3, -2]),
                    line("........X...............X......-"),
                    line("......-....-..........-.......rX"),
                    line("xxx.r.xox.xxx.r.x.xxr.x.xxx.r.rr"),
                    line("......x...............x........."),
                    line("..x..x..x.....x...x..x..x......."),
                    line("...x......x........x......x..x.."),
                    tuned("............................xxxx", &[7, 5, 2, 0]),
                ],
                moves: &[Move {
                    target: of_voice(3, VoiceParam::Tune),
                    amount: 30,
                    every: NoteValue::Eighth,
                    values: &[0, 0, 30, 0, 0, 60, -40, 90],
                }],
            },
        ],
    },
    FactoryKit {
        name: "Skins",
        kit: Kit {
            bpm: 102.0,
            drive: 0.35,
            level: 1.00,
            coupling: 0.0,
            delay: delay(DelaySync::Eighth, 0.20, 0.50),
            reverb: reverb(0.22, 0.60),
            voices: [
                on_note(
                    36,
                    sends(
                        0.0,
                        0.05,
                        tune(0.10, decay(0.30, sound(Model::Skin, 0, 1.00, 0.0))),
                    ),
                ),
                on_note(38, sends(0.0, 0.18, sound(Model::Wires, 0, 1.00, -0.05))),
                on_note(
                    42,
                    choked(sends(0.0, 0.06, sound(Model::Plate, 0, 0.51, -0.35))),
                ),
                on_note(41, sends(0.0, 0.18, sound(Model::Skin, 0, 1.00, 0.40))),
                on_note(
                    48,
                    sends(0.0, 0.18, tune(0.60, sound(Model::Skin, 0, 0.87, -0.40))),
                ),
                on_note(54, sends(0.0, 0.18, sound(Model::Skin, 1, 0.66, 0.25))),
                sends(0.0, 0.12, sound(Model::Grains, 2, 0.50, 0.50)),
                on_note(76, sends(0.0, 0.20, sound(Model::Bar, 0, 0.74, -0.50))),
            ],
        },
        swing: 56,
        patterns: [
            Beat {
                lines: [
                    line("X..o..x...X...o.X..o..xo..X....."),
                    line("....X..-.-..X..-....X..-.-..X.-o"),
                    line("x-o-x-o-x-o-x-o-"),
                    line("..............................x."),
                    line("............................xx.."),
                    line("..o...o...o..o.."),
                    line("..-...o...-...o."),
                    line("................"),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X.....x.X.....x.X.....x.X..x...."),
                    line("....X.......X..-....X.......X..."),
                    line("x.o.x.o.x.o.x.o."),
                    tuned("x..o..x...o.....x..o..x...x.....", &[0, 0, -3]),
                    tuned("..o..x...x..o.x...o..x...x..xxxx", &[0, 3, 0, 5]),
                    line("x.oox.oox.oox.oo"),
                    line("o-x-o-x-o-x-o-x-"),
                    tuned("x..x..x...x.x...", &[0, 0, 0, 5, 5]),
                ],
                moves: &[Move {
                    target: of_voice(5, VoiceParam::Shape),
                    amount: 60,
                    every: NoteValue::Eighth,
                    values: &[0, -60, 0, -100, 0, -30, -80, 20],
                }],
            },
        ],
    },
    FactoryKit {
        name: "Water",
        kit: Kit {
            bpm: 96.0,
            drive: 0.00,
            level: 0.85,
            coupling: 0.0,
            delay: delay(DelaySync::EighthDotted, 0.50, 0.65),
            reverb: reverb(0.55, 0.65),
            voices: [
                sound(Model::Kick, 1, 0.51, 0.0),
                on_note(38, sends(0.0, 0.25, sound(Model::Drops, 1, 1.00, 0.10))),
                on_note(42, sends(0.10, 0.08, sound(Model::Drops, 2, 0.87, -0.30))),
                sends(0.40, 0.30, sound(Model::Drops, 0, 0.45, 0.45)),
                on_note(45, sends(0.15, 0.20, sound(Model::Bubbles, 0, 0.65, -0.35))),
                on_note(47, sends(0.30, 0.25, sound(Model::Bubbles, 1, 0.56, 0.30))),
                sends(0.0, 0.25, sound(Model::Bubbles, 2, 0.40, -0.10)),
                sends(0.10, 0.20, sound(Model::Skin, 2, 0.77, 0.0)),
            ],
        },
        swing: 54,
        patterns: [
            Beat {
                lines: [
                    line("X......x..X.....X......x..X..o.."),
                    line("....X.......X..."),
                    line("x-o-x-oox-o-x-xo"),
                    tuned("...x......x.....", &[0, 5, 0, -5]),
                    tuned("..x...x......x..", &[0, 0, 7, 5]),
                    tuned("..........x....x..........x.....", &[0, 5, 3]),
                    line("................x..............."),
                    line("................................"),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X.....x...X.....X..x......X....."),
                    line("....X.......X..o....X.......X.xo"),
                    line("x-oox-oox-oox-xo"),
                    tuned("x..x..x..x..x...", &[0, 5, 7, 12, -5]),
                    tuned("..x..x..x...x.x.", &[0, 7, 5, 0, -5, 3, 7]),
                    tuned("......x...x.......x.......x..x..", &[0, 5, -2]),
                    line("x..............................."),
                    tuned("...o..o....o..o.", &[0, 3, 0, 7]),
                ],
                moves: &[
                    Move {
                        target: of_voice(3, VoiceParam::Color),
                        amount: 60,
                        every: NoteValue::Eighth,
                        values: &[0, -50, 50, 0, 80, -30, 20],
                    },
                    Move {
                        target: ParamId::Kit(KitParam::DelayFeedback),
                        amount: 30,
                        every: NoteValue::Half,
                        values: &[0, 0, 0, 100],
                    },
                ],
            },
        ],
    },
    FactoryKit {
        name: "Scrap",
        kit: Kit {
            bpm: 132.0,
            drive: 0.35,
            level: 0.52,
            coupling: 0.0,
            delay: delay(DelaySync::Sixteenth, 0.45, 0.40),
            reverb: reverb(0.30, 0.45),
            voices: [
                sound(Model::Kick, 2, 0.26, 0.0),
                on_note(
                    38,
                    sends(0.0, 0.20, driven(0.20, sound(Model::Plate, 2, 0.32, 0.0))),
                ),
                on_note(40, sends(0.0, 0.10, sound(Model::Wires, 1, 0.59, -0.20))),
                on_note(42, choked(sound(Model::Hat, 0, 0.34, 0.25))),
                on_note(46, choked(sound(Model::Plate, 0, 0.47, 0.25))),
                sends(0.25, 0.10, sound(Model::Tom, 2, 0.21, -0.50)),
                on_note(39, sends(0.0, 0.25, sound(Model::Snare, 2, 0.37, 0.05))),
                on_note(70, sends(0.15, 0.10, sound(Model::Grains, 1, 0.34, 0.50))),
            ],
        },
        swing: 50,
        patterns: [
            Beat {
                lines: [
                    line("X..X..X.X..X..x."),
                    line("....X.......X..."),
                    line("..x....x..x....."),
                    line("xoxoxoxoxoxoxoxo"),
                    line("......x.......x."),
                    line("...............x..........x....."),
                    line("............X..............-X..."),
                    line("x.......o......."),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X.X...X.X.X..X..X.X...X.X..XX.r."),
                    line("....X.......X..x....X..x....X.x."),
                    line("x..x..x..x..x..."),
                    line("xxoxxxoxxxoxxxrx"),
                    line("..x...x...x...x."),
                    tuned("...x..x....x..x.", &[0, 12, 5, -7]),
                    line("....X.......X..."),
                    line("x...o...x..oo..."),
                ],
                moves: &[
                    Move {
                        target: of_voice(1, VoiceParam::Tune),
                        amount: 40,
                        every: NoteValue::Quarter,
                        values: &[0, 0, 0, -50, 0, 40, 0, -90],
                    },
                    Move {
                        target: ParamId::Kit(KitParam::Drive),
                        amount: 40,
                        every: NoteValue::Half,
                        values: &[0, 0, 0, 100],
                    },
                ],
            },
        ],
    },
    FactoryKit {
        name: "Wood and Glass",
        kit: Kit {
            bpm: 110.0,
            drive: 0.00,
            level: 1.00,
            coupling: 0.0,
            delay: delay(DelaySync::EighthDotted, 0.40, 0.60),
            reverb: reverb(0.50, 0.70),
            voices: [
                sound(Model::Kick, 0, 0.51, 0.0),
                on_note(76, sends(0.0, 0.15, sound(Model::Bar, 0, 0.92, -0.25))),
                on_note(
                    77,
                    sends(0.0, 0.18, tune(0.35, sound(Model::Bar, 0, 1.00, 0.25))),
                ),
                on_note(
                    80,
                    sends(0.20, 0.25, decay(0.45, sound(Model::Bar, 1, 0.30, 0.40))),
                ),
                on_note(81, sends(0.35, 0.35, sound(Model::Bar, 2, 0.34, -0.45))),
                sends(0.0, 0.10, sound(Model::Grains, 0, 0.35, 0.55)),
                on_note(54, sends(0.0, 0.20, sound(Model::Skin, 1, 0.83, 0.0))),
                on_note(75, sends(0.25, 0.15, sound(Model::Bell, 1, 0.39, 0.10))),
            ],
        },
        swing: 52,
        patterns: [
            Beat {
                lines: [
                    line("X.....x...X....."),
                    line("..x..x....x..x.."),
                    line("x...x..x...x...."),
                    tuned(
                        "x..x..x..x..x...x..x..x...x.x...",
                        &[0, 7, 12, 7, 3, -2, 5, 10],
                    ),
                    tuned("..............x...............x.", &[0, 5]),
                    line("o-x-o-x-o-x-o-x-"),
                    line("....x.......x..o"),
                    line("................"),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X.....x...X..x.."),
                    line("x.xx.xx.x.xx.x.x"),
                    tuned("x...x..x...xx..x", &[0, 0, 5]),
                    tuned(
                        "x.xx..x.x..x..x.x.xx..x.x..x.x.x",
                        &[0, 12, 7, 3, 10, 7, 5, -2],
                    ),
                    tuned("....x.....x.........x...x.....x.", &[0, 7, 5, 12, 3]),
                    line("ooxoooxoooxoooxo"),
                    line("....X..o....X.o."),
                    line("...x..x....x...."),
                ],
                moves: &[Move {
                    target: of_voice(3, VoiceParam::Shape),
                    amount: 50,
                    every: NoteValue::Quarter,
                    values: &[0, 30, 0, 80, -40, 0, 60],
                }],
            },
        ],
    },
    FactoryKit {
        name: "Dust",
        kit: Kit {
            bpm: 84.0,
            drive: 0.25,
            level: 0.72,
            coupling: 0.0,
            delay: delay(DelaySync::Quarter, 0.35, 0.25),
            reverb: reverb(0.30, 0.25),
            voices: [
                driven(0.20, sound(Model::Kick, 0, 0.61, 0.0)),
                sends(0.0, 0.15, driven(0.20, sound(Model::Snare, 1, 0.64, 0.0))),
                sends(0.0, 0.20, sound(Model::Clap, 2, 1.00, 0.15)),
                choked(sound(Model::Hat, 0, 0.78, 0.20)),
                on_note(46, choked(sound(Model::Hat, 1, 0.26, 0.20))),
                sound(Model::Grains, 1, 0.30, 0.0),
                sends(0.45, 0.30, sound(Model::Bell, 2, 0.20, -0.40)),
                sends(0.0, 0.15, sound(Model::Tom, 0, 0.41, -0.25)),
            ],
        },
        swing: 62,
        patterns: [
            Beat {
                lines: [
                    line("X......x..X.....X.....x...X....."),
                    line("....X.......X..-....X....-..X..."),
                    line("............o..............-...."),
                    line("x.o.x.oox.o.x.o."),
                    line("..............x................."),
                    line("x.....-...o....."),
                    tuned("..x.............", &[0, 3, 7, 5]),
                    line("................"),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X..x...x..X.....X..o..x..xX....."),
                    line("....X..-.-..X..-....X..-.-..X.o-"),
                    line("....o.......o......."),
                    line("xoo.x.ooxoo.x.r."),
                    line("......x................."),
                    line("x..-..-...o..-.."),
                    tuned("..x..x....x.....", &[0, 7, 3, 10, 5]),
                    tuned("..............................xx", &[5, 0]),
                ],
                moves: &[Move {
                    target: of_voice(3, VoiceParam::Color),
                    amount: 40,
                    every: NoteValue::Eighth,
                    values: &[0, -60, 30, -20, 60],
                }],
            },
        ],
    },
    FactoryKit {
        name: "Temple",
        kit: Kit {
            bpm: 72.0,
            drive: 0.30,
            level: 1.00,
            coupling: 0.0,
            delay: delay(DelaySync::QuarterDotted, 0.45, 0.45),
            reverb: reverb(0.75, 0.50),
            voices: [
                on_note(
                    36,
                    sends(0.0, 0.20, tune(0.05, sound(Model::Skin, 0, 1.00, 0.0))),
                ),
                on_note(
                    41,
                    sends(0.0, 0.25, tune(0.40, sound(Model::Skin, 1, 0.90, 0.35))),
                ),
                sends(0.0, 0.25, sound(Model::Plate, 1, 0.44, -0.15)),
                on_note(81, sends(0.30, 0.40, sound(Model::Bar, 2, 0.35, 0.45))),
                sends(0.25, 0.35, sound(Model::Bell, 2, 0.20, -0.45)),
                on_note(38, sends(0.0, 0.30, sound(Model::Wires, 2, 0.59, 0.10))),
                sends(0.35, 0.35, sound(Model::Drops, 0, 0.53, -0.30)),
                on_note(39, sends(0.0, 0.40, sound(Model::Clap, 1, 0.20, 0.0))),
            ],
        },
        swing: 50,
        patterns: [
            Beat {
                lines: [
                    line("X.......x..x....X.......x......."),
                    line("....o..x....o.x.....o..x....x.o."),
                    line("X..............................."),
                    tuned("..............x.......x.........", &[0, -5, 3]),
                    tuned("......x...................x.....", &[0, 7, 5]),
                    line("............................o..."),
                    line("..........x................x...."),
                    line("................"),
                ],
                moves: &[],
            },
            Beat {
                lines: [
                    line("X..x..x.X..x....X..x..x.X.x.x.x."),
                    line("..o.x.o...o.x.oo..o.x.o...o.xxoo"),
                    line("X.......................o......."),
                    tuned("....x.....x.......x.....x....x..", &[0, 7, -5, 3, 10]),
                    tuned("......x.......x...........x.....", &[0, 7, 5]),
                    line("............o..-............o.r."),
                    line("..x.......x......x.........x...."),
                    line("............................X..."),
                ],
                moves: &[Move {
                    target: ParamId::Kit(KitParam::ReverbDecay),
                    amount: 30,
                    every: NoteValue::Whole,
                    values: &[0, 60],
                }],
            },
        ],
    },
];

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use noctum_core::{
        control::TransportCommand,
        sequencer::{MAX_ROWS, MAX_STEPS, RowKind},
    };

    use crate::{Synth, effects_memory_len};

    use super::*;

    #[test]
    fn the_kits_are_in_range_and_use_every_model() {
        for factory in &FACTORY_KITS {
            assert_eq!(factory.kit.validated(), factory.kit, "{}", factory.name);
            for (index, voice) in factory.kit.voices.iter().enumerate() {
                let others = &factory.kit.voices[..index];
                let is_taken = others.iter().any(|other| other.note == voice.note);
                assert!(!is_taken, "{}: two on {}", factory.name, voice.note);
            }
        }
        for model in Model::ALL {
            let mut voices = FACTORY_KITS.iter().flat_map(|factory| factory.kit.voices);
            assert!(voices.any(|voice| voice.model == model), "{model:?}");
        }
    }

    #[test]
    fn the_kits_are_about_as_loud_as_each_other() {
        const RATE: f32 = 24_000.0;
        let loudness = |factory: &FactoryKit| {
            let mut program = factory.program();
            let memory = vec![0.0; effects_memory_len(RATE)];
            let mut engine = Synth::with_patterns(RATE, memory).unwrap();
            engine.set_kit(&program.kit);
            engine.set_patterns(Some(&mut program.patterns));
            engine.run_patterns(TransportCommand::Start);
            let mut played = vec![0.0; 2 * 8 * RATE as usize];
            engine.process_interleaved(&mut played, 2);
            assert!(played.iter().all(|sample| sample.abs() <= 1.0));
            let power: f32 = played.iter().map(|sample| sample * sample).sum();
            10.0 * (power / played.len() as f32).log10()
        };
        for factory in &FACTORY_KITS {
            let loudness = loudness(factory);
            let name = factory.name;
            assert!((-20.0..-11.0).contains(&loudness), "{name}: {loudness} dB");
        }
    }

    #[test]
    fn the_patterns_are_as_they_are_written() {
        for factory in &FACTORY_KITS {
            let program = factory.program();
            assert_eq!(program.patterns.patterns().len(), 2);
            let mut hit = [false; VOICES];
            for (pattern, beat) in program.patterns.patterns().iter().zip(&factory.patterns) {
                let rows = (VOICES + beat.moves.len()).min(MAX_ROWS);
                assert_eq!(pattern.rows.len(), rows, "{}", factory.name);
                for (voice, (row, line)) in pattern.rows.iter().zip(&beat.lines).enumerate() {
                    assert!(line.steps.len() <= MAX_STEPS);
                    let written = line.steps.bytes().filter(|step| *step != b'.').count();
                    let steps = &row.note_steps()[..line.steps.len()];
                    assert_eq!(steps.iter().filter(|step| step.on).count(), written);
                    hit[voice] |= written > 0;
                }
                for row in pattern.rows.iter().skip(VOICES) {
                    assert!(matches!(row.settings.kind, RowKind::Param(_)));
                }
            }
            assert_eq!(hit, [true; VOICES], "{}", factory.name);
        }
    }
}
