//! A long random walk over the encoders, with everything the synth and the host
//! can do in between. Each line of the file stands for a stretch of it, and takes
//! in all that the panel gave: pixels, requests, names and return values.

use std::{
    collections::{BTreeSet, VecDeque},
    thread,
};

use embedded_graphics::pixelcolor::Rgb565;

use noctum_core::sequencer::{
    ParamSettings, ParamTarget, Pattern, PatternBank, PatternEdit, Percent, RowKind, RowSettings,
};
use noctum_hesper::instrument::{
    ControlMessage, DedicatedModSource, FilterParam, GlobalParam, LayerId, LayerMode, LayerPatch,
    LayerTarget, MIDI_CC_FILTER_CUTOFF, MIDI_CC_FILTER_RESONANCE, MOD_MATRIX_FREE_SLOT_COUNT,
    ModDestination, ModRoute, ModSource, ParamId, ParamKind, master_volume_from_step,
};
use noctum_hesper_panel::{
    Panel,
    ui::{
        nav::{Buffers, Input, Instrument},
        pattern::Playback,
    },
};

use crate::{
    ledger::{Hasher, Ledger},
    screens::TABS,
    stage::{BAR_PIXELS, Call, Place, Stage, WIDTH, draw, name_of},
};

const STEPS: usize = 5000;
/// Steps that one line stands for.
const STRETCH: usize = 250;

/// What a walk goes with: each is one of the host's to offer.
#[derive(Clone, Copy)]
struct Options {
    actions: bool,
    autoload: bool,
    midi_channel: bool,
}

#[test]
fn a_random_walk_does_as_recorded() {
    let mut walks = Vec::new();
    // Micro 1 or 4 or a Mini: how many voices there are changes the unison.
    for (layers, voices) in [(1, [1, 3, 4, 16]), (2, [4, 6, 6, 16])] {
        for choice in 0..8usize {
            let options = Options {
                actions: choice & 1 != 0,
                autoload: choice & 2 != 0,
                midi_channel: choice & 4 != 0,
            };
            let instrument = Instrument {
                voices: voices[choice / 2],
                layers,
            };
            walks.push((
                format!("layers-{layers}/options-{choice}"),
                instrument,
                options,
            ));
        }
    }
    let walked: Vec<Walked> = thread::scope(|scope| {
        let threads: Vec<_> = walks
            .iter()
            .enumerate()
            .map(|(seed, &(_, instrument, options))| {
                scope.spawn(move || walk(seed as u64, instrument, options))
            })
            .collect();
        threads
            .into_iter()
            .map(|walk| walk.join().unwrap())
            .collect()
    });

    let mut ledger = Ledger::open("walk.txt");
    for ((name, ..), walked) in walks.iter().zip(&walked) {
        for (stretch, (hash, picture)) in walked.stretches.iter().enumerate() {
            let first = stretch * STRETCH;
            ledger.check(format!("{name}/from-{first:04}"), *hash, picture);
        }
    }
    ledger.close();
    check_coverage(&walks, &walked);
}

/// A walk that went nowhere would prove nothing.
fn check_coverage(walks: &[(String, Instrument, Options)], walked: &[Walked]) {
    let mut asked = BTreeSet::new();
    for ((name, instrument, options), walked) in walks.iter().zip(walked) {
        for place in places(instrument.layers) {
            assert!(
                walked.places.contains(&title_of(*instrument, place)),
                "{name}: {place:?}"
            );
        }
        for tab in 0..TABS {
            assert!(
                walked.tabs.contains(&strip_of(*instrument, tab)),
                "{name}: tab {tab}"
            );
        }
        for (call, offered) in [
            ("save", options.actions),
            ("init", options.actions),
            ("channel", options.midi_channel),
        ] {
            assert_eq!(walked.asked.contains(call), offered, "{name}: {call}");
        }
        asked.extend(&walked.asked);
    }
    let every = [
        "parameter",
        "slot",
        "source",
        "destination",
        "amount",
        "pattern",
        "transport",
        "edit layer",
        "global",
        "load",
        "channel",
        "save",
        "init",
    ];
    assert_eq!(asked, BTreeSet::from(every));
}

struct Walked {
    /// The hash of each stretch, and the last picture in it.
    stretches: Vec<(u64, Vec<Rgb565>)>,
    /// The titles and rows of tabs that were on the screen.
    places: BTreeSet<Vec<u16>>,
    tabs: BTreeSet<Vec<u16>>,
    /// The kinds of requests that the host got.
    asked: BTreeSet<&'static str>,
}

fn walk(seed: u64, instrument: Instrument, options: Options) -> Walked {
    let mut panel = Panel::new("WALK", instrument);
    if options.actions {
        panel = panel.with_program_actions();
    }
    if options.midi_channel {
        panel.set_midi_channel(3);
    }
    panel.set_autoload(options.autoload);

    let mut stage = Stage::with(panel, instrument);
    let mut random = Random(seed);
    let mut inputs = VecDeque::new();
    let mut walked = Walked {
        stretches: Vec::new(),
        places: BTreeSet::new(),
        tabs: BTreeSet::new(),
        asked: BTreeSet::new(),
    };
    let mut picture = Vec::new();
    let mut hasher = Hasher::new();
    for step in 1..=STEPS {
        if random.one_in(4) {
            something_happens(&mut stage, &mut random);
        }
        step_once(
            &mut stage,
            &mut random,
            &mut inputs,
            &mut hasher,
            &mut picture,
        );
        for call in stage.host.calls.drain(..) {
            walked.asked.insert(kind_of(call));
            hasher.write(format!("{call:?}").as_bytes());
        }
        if !picture.is_empty() {
            walked.places.insert(title(&picture));
            walked.tabs.insert(strip(&picture));
        }
        if step % STRETCH == 0 {
            walked.stretches.push((hasher.finish(), picture.clone()));
            hasher = Hasher::new();
        }
    }
    walked
}

/// One turn of a firmware's loop.
pub fn step_once(
    stage: &mut Stage,
    random: &mut Random,
    inputs: &mut VecDeque<Input>,
    hasher: &mut Hasher,
    picture: &mut Vec<Rgb565>,
) {
    if random.one_in(2) {
        let bar = stage.bar();
        hasher.write(&[1, u8::from(bar.is_some())]);
        hasher.picture(&bar.unwrap_or_default());
    }
    stage.sync();
    stage.host.refuse = random.one_in(8);
    if inputs.is_empty() {
        gesture(random, inputs);
    }
    if let Some(input) = inputs.pop_front() {
        let accepted = stage.panel.handle(input, &mut stage.host);
        hasher.write(&[2, u8::from(accepted), stage.panel.bank_filter()]);
    }
    while let Some((bank, program)) = stage.panel.missing_name() {
        hasher.write(&[3, bank, program]);
        // The store is busy: the name comes later.
        if random.one_in(6) {
            break;
        }
        let name = name_of(bank, program);
        stage.panel.set_name(bank, program, &name);
    }
    let mut buffers = Buffers::default();
    let frame = stage.panel.frame(&mut buffers);
    hasher.write(&[4, u8::from(frame.is_some())]);
    if let Some(frame) = frame {
        *picture = draw(&frame);
        hasher.picture(picture);
    }
}

/// What the player does next: mostly what makes sense, and now and then anything.
fn gesture(random: &mut Random, inputs: &mut VecDeque<Input>) {
    use Input::{
        Hold, Press, Release, Shift, Transport, Turn, ValuePress, ValueRelease, ValueSpin,
        ValueTurn,
    };
    let column = random.below(4);
    let detents = random.detents();
    match random.below(27) {
        0..=2 => inputs.push_back(Turn(detents)),
        // Any tab or row, from the first one.
        3 => inputs.extend([Turn(-20), Turn(random.below(20) as i8)]),
        4..=8 => inputs.extend([ValueTurn(column, detents), ValueTurn(column, detents)]),
        9 => {
            let gain = [2, 5][random.below(2)];
            inputs.extend([ValueSpin(column, detents.signum(), gain); 3]);
        }
        10..=12 => inputs.extend([ValuePress(column), ValueRelease(column)]),
        13 => inputs.extend([
            ValuePress(column),
            ValueTurn(column, detents),
            ValueSpin(column, detents.signum(), 5),
            ValueRelease(column),
        ]),
        14 => inputs.extend([Press, Release]),
        // Another view from the menu, or a look at it.
        15 => inputs.extend([Press, Hold, Release, Turn(detents), Press, Release]),
        16 => inputs.extend([
            Press,
            Hold,
            Release,
            ValueTurn(column, detents),
            Press,
            Hold,
        ]),
        17 => inputs.extend([Press, Turn(detents.signum()), Release]),
        18 => inputs.extend([Press, ValuePress(column), ValueRelease(column), Release]),
        19 => inputs.extend([Press, ValueTurn(0, detents), Release]),
        20 => inputs.extend([
            Shift(true),
            Press,
            Release,
            ValueTurn(column, detents),
            Shift(false),
        ]),
        21 => inputs.extend([
            Shift(true),
            ValuePress(column),
            ValueRelease(column),
            Shift(false),
        ]),
        22 => inputs.push_back(Transport),
        // Any tab of the parameters, which have the most to show; often the last,
        // whose knobs are the host's.
        23 | 24 => inputs.extend([
            Press,
            ValuePress(1),
            ValueRelease(1),
            Release,
            Turn(-20),
            Turn(if random.one_in(4) {
                TABS as i8 - 1
            } else {
                random.below(TABS) as i8
            }),
            ValueTurn(column, detents),
            ValueTurn(column, detents),
        ]),
        // The patches, and twice the push that saves over one.
        25 => inputs.extend([
            Press,
            ValuePress(0),
            ValueRelease(0),
            Release,
            Turn(detents),
            ValuePress(1),
            ValueRelease(1),
            ValuePress(1),
            ValueRelease(1),
        ]),
        _ => {
            // An encoder the panel does not have, too.
            let column = random.below(6);
            let any = [
                Turn(detents),
                Press,
                Release,
                Hold,
                ValueTurn(column, detents),
                ValueSpin(column, detents, 200),
                ValuePress(column),
                ValueRelease(column),
                Transport,
                Shift(random.one_in(4)),
            ];
            inputs.push_back(any[random.below(any.len())]);
        }
    }
}

/// Something the synth or the host does on its own.
fn something_happens(stage: &mut Stage, random: &mut Random) {
    let program = (random.below(8) as u8, random.below(128) as u8);
    match random.below(20) {
        0..=2 => {
            stage.layer = random_patch(random);
            stage.publish();
        }
        3 => {
            stage.mode = [LayerMode::Normal, LayerMode::Stack, LayerMode::Split][random.below(3)];
            stage.split = random.below(121) as u8;
            stage.edit = [LayerId::A, LayerId::B][random.below(2)];
            stage.publish();
        }
        4 | 5 => {
            let count = random.below(3);
            stage.patterns = (count > 0).then(|| {
                let patterns: Vec<_> = (0..count).map(|_| random_pattern(random)).collect();
                PatternBank::from_patterns(patterns, random.below(count) as u8)
            });
            stage.publish();
        }
        // Reports of the sequencer that agree with the last push, or do not.
        6..=8 => {
            let running = random.one_in(2);
            let steps =
                std::array::from_fn(|_| (!random.one_in(4)).then(|| random.below(64) as u8));
            stage.status.set_playback(Playback { running, steps });
        }
        9 => stage.status.set_program(program.0, program.1),
        10 => stage.status.set_program(0, program.1 % 12),
        11 => stage.status.mark_edited(),
        12 => {
            // Over the one that plays, or another.
            let playing = stage.status.program().program;
            let (bank, program) = playing.filter(|_| random.one_in(2)).unwrap_or(program);
            stage.status.stored_over(bank, program);
            stage.panel.forget_name(bank, program);
        }
        13 => stage.status.clear_program(),
        // The Master volume as it was, or a new one.
        14 => {
            let gain = stage.status.master_volume();
            stage.status.observe(GlobalParam::MasterVolume(gain));
        }
        15 => {
            let gain = if random.one_in(2) {
                master_volume_from_step(random.below(40) as u8)
            } else {
                random.share()
            };
            stage.status.observe(GlobalParam::MasterVolume(gain));
        }
        16 => {
            stage.status.set_audio_streaming(random.one_in(2));
            stage.status.set_midi_connected(!random.one_in(4));
            stage.status.midi_activity();
        }
        17 => {
            let (left, right) = (random.share(), random.share());
            stage.status.add_output(&[(left, -right), (0.1, 0.0)]);
            stage.status.add_load(random.below(110) as u32, 100);
            stage.status.set_voices(random.below(17));
            stage.status.set_voice_mask(random.next() as u32);
        }
        18 => stage.panel.set_bank_filter(random.below(10) as u8),
        _ => {
            // A controller moves the filter, which only the voices know.
            let controller = [MIDI_CC_FILTER_CUTOFF, MIDI_CC_FILTER_RESONANCE][random.below(2)];
            let value = random.share();
            stage
                .feed
                .observe(ControlMessage::ControlChange { controller, value });
            stage.feed.publish(
                &stage.mirror,
                &stage.layer,
                stage.patterns.as_ref(),
                stage.mode,
                stage.split,
                stage.edit,
            );
            stage.feed.observe(ControlMessage::SetParam {
                target: LayerTarget::Edit,
                param: ParamId::Filter(FilterParam::Cutoff).into(),
                value: 440.0,
            });
        }
    }
}

fn random_patch(random: &mut Random) -> LayerPatch {
    let mut layer = LayerPatch::default();
    LayerPatch::default().for_each_param(|id, _| {
        let spec = id.spec();
        let value = match spec.kind {
            ParamKind::Toggle => random.below(2) as f32,
            ParamKind::Choice { count, .. } => random.below(count) as f32,
            ParamKind::Continuous(_) => match random.below(8) {
                0 => spec.min,
                1 => spec.max,
                _ => spec.min + random.share() * (spec.max - spec.min),
            },
        };
        layer.set_param(id, value);
    });
    let free = (0..MOD_MATRIX_FREE_SLOT_COUNT).map(ModRoute::Free);
    let fixed = DedicatedModSource::ALL.into_iter().map(ModRoute::Dedicated);
    for route in free.chain(fixed) {
        layer.mod_matrix.set(
            route,
            random.one_in(2),
            ModSource::from_index(random.below(ModSource::ALL.len())),
            ModDestination::from_index(random.below(ModDestination::COUNT)),
            (random.below(201) as f32 - 100.0) / 100.0,
        );
    }
    layer
}

/// Within what a pattern can hold in every build: 8 rows of 64 steps.
fn random_pattern(random: &mut Random) -> Pattern {
    let mut pattern = Pattern::default();
    let of_notes = random.one_in(2);
    for row in 0..random.below(8) {
        let step_count = 1 + random.below(64) as u8;
        let kind = if of_notes {
            RowSettings::for_note(24 + random.below(72) as u8)
        } else if row == 0 {
            RowSettings {
                kind: RowKind::Gate,
                ..RowSettings::default()
            }
        } else {
            let target = match random.below(6) {
                0 => ParamTarget::Off,
                1 => ParamTarget::GlideTime { row: 1 },
                _ => {
                    let index = random.below(ModDestination::COUNT);
                    ParamTarget::Destination(ModDestination::from_index(index).into())
                }
            };
            RowSettings::for_param(ParamSettings {
                target,
                ..ParamSettings::default()
            })
        };
        let settings = RowSettings {
            step_count,
            muted: random.one_in(6),
            ..kind
        };
        pattern.apply(PatternEdit::InsertRow {
            row: row as u8,
            settings,
        });
        let Some(added) = pattern.rows.last_mut() else {
            continue;
        };
        if of_notes || row == 0 {
            for step in added.note_steps_mut().iter_mut().take(64) {
                step.on = random.one_in(2);
                step.pitch = random.below(25) as i8 - 12;
            }
        } else {
            for step in added.param_steps_mut().iter_mut().take(64) {
                step.on = !random.one_in(4);
                step.value = Percent::from_percent(random.below(101) as f32);
            }
        }
    }
    pattern
}

fn kind_of(call: Call) -> &'static str {
    match call {
        Call::Load(..) => "load",
        Call::MidiChannel(_) => "channel",
        Call::Save(..) => "save",
        Call::Init => "init",
        #[cfg(feature = "settings")]
        Call::Setting(_) => "setting",
        Call::Control(command) => match command {
            ControlMessage::SetParam { .. } => "parameter",
            ControlMessage::SetModulation { .. } => "slot",
            ControlMessage::SetModulationSource { .. } => "source",
            ControlMessage::SetModulationDestination { .. } => "destination",
            ControlMessage::SetModulationAmount { .. } => "amount",
            ControlMessage::EditPattern { .. } => "pattern",
            ControlMessage::RunSequencer { .. } => "transport",
            ControlMessage::SetEditLayer(_) => "edit layer",
            ControlMessage::SetGlobalParam { .. } => "global",
            other => panic!("the panel never asks for {other:?}"),
        },
    }
}

fn places(layers: usize) -> impl Iterator<Item = Place> {
    let all = [Place::Patches, Place::Matrix, Place::Sequencer];
    all.into_iter().chain((layers > 1).then_some(Place::Layers))
}

/// How the title of a view reads on the screen, to tell which one is open
/// without asking the panel.
fn title_of(instrument: Instrument, place: Place) -> Vec<u16> {
    let mut stage = Stage::new(instrument);
    stage.open(place);
    title(&stage.picture())
}

/// The same for a tab of the parameters.
fn strip_of(instrument: Instrument, tab: usize) -> Vec<u16> {
    let mut stage = Stage::new(instrument);
    stage.tab(tab);
    strip(&stage.picture())
}

fn title(picture: &[Rgb565]) -> Vec<u16> {
    top_rows(picture, 90)
}

fn strip(picture: &[Rgb565]) -> Vec<u16> {
    top_rows(picture, WIDTH)
}

/// The rows below the status bar that hold the title or the tabs.
fn top_rows(picture: &[Rgb565], width: usize) -> Vec<u16> {
    use embedded_graphics::prelude::IntoStorage;
    picture[BAR_PIXELS..]
        .chunks(WIDTH)
        .take(19)
        .flat_map(|row| row[..width].iter().map(|pixel| pixel.into_storage()))
        .collect()
}

/// SplitMix64, so that the walk is the same everywhere.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, count: usize) -> usize {
        (self.next() >> 32) as usize % count
    }

    pub fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    /// 0 to 1, in steps of a thousandth.
    pub fn share(&mut self) -> f32 {
        self.below(1001) as f32 / 1000.0
    }

    /// Mostly one, either way.
    pub fn detents(&mut self) -> i8 {
        let size = [1, 1, 1, 2, 3, 12][self.below(6)];
        if self.one_in(2) { -size } else { size }
    }
}
