//! Every view with values that change what it draws.

use noctum_core::sequencer::{
    ParamSettings, ParamTarget, Pattern, PatternBank, PatternEdit, Percent, RowKind, RowSettings,
};
use noctum_hesper::instrument::{
    DedicatedModSource, EffectParam, EffectType, GlobalParam, LayerId, LayerMode, LayerPatch,
    LfoParam, LfoSlot, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, ModRoute, ModSource, OscParam,
    OscSlot, ParamId, ParamKind, UnisonMode, VoiceParam, master_volume_from_step,
};
use noctum_hesper_panel::{
    Panel,
    ui::{
        nav::{Input, Instrument},
        pattern::Playback,
    },
};

use crate::{
    ledger::{Ledger, hash_of},
    stage::{ONE_LAYER, Place, Stage, TWO_LAYERS},
};

pub const TABS: usize = 20;
const COLUMNS: usize = 4;
const UNISON_TAB: usize = 3;
const GLIDE_TAB: usize = 4;
const ENV3_TAB: usize = 11;
const FIRST_LFO_TAB: usize = 13;
const FX_TAB: usize = 17;
const MISC_TAB: usize = 19;
const LFOS: [LfoSlot; 4] = [LfoSlot::Lfo1, LfoSlot::Lfo2, LfoSlot::Lfo3, LfoSlot::Lfo4];
/// Rows of the mod matrix.
const ROUTES: usize = MOD_MATRIX_FREE_SLOT_COUNT + DedicatedModSource::COUNT;

#[test]
fn every_screen_is_drawn_as_recorded() {
    let mut ledger = Ledger::open("screens.txt");
    first_frames(&mut ledger);
    tabs(&mut ledger);
    knob_ends(&mut ledger);
    lfos(&mut ledger);
    effects(&mut ledger);
    unison_and_glide(&mut ledger);
    misc(&mut ledger);
    layers(&mut ledger);
    matrix(&mut ledger);
    sequencer(&mut ledger);
    patches(&mut ledger);
    menus(&mut ledger);
    status_bar(&mut ledger);
    ledger.close();
}

/// What the panel shows before the synth has told it anything.
fn first_frames(ledger: &mut Ledger) {
    for (name, instrument) in [("one-layer", ONE_LAYER), ("two-layers", TWO_LAYERS)] {
        let mut stage = Stage::new(instrument);
        let picture = stage.picture_as_it_is();
        ledger.check(format!("first/{name}"), hash_of(&picture), &picture);
        bar(ledger, format!("first/bar-{name}"), &mut stage);
        for place in [Place::Patches, Place::Matrix, Place::Sequencer] {
            let mut stage = Stage::new(instrument);
            stage.open(place);
            shot(ledger, format!("first/{name}/{place:?}"), &mut stage);
        }
    }
    let mut stage = Stage::new(TWO_LAYERS);
    stage.open(Place::Layers);
    shot(ledger, "first/two-layers/Layers".into(), &mut stage);
}

fn tabs(ledger: &mut Ledger) {
    for (name, layer) in [("init", LayerPatch::default()), ("far", far_patch())] {
        let mut stage = playing(TWO_LAYERS, layer);
        for tab in 0..TABS {
            stage.tab(tab);
            shot(ledger, format!("tab/{tab:02}/{name}"), &mut stage);
        }
    }
}

fn knob_ends(ledger: &mut Ledger) {
    for tab in 0..TABS {
        for column in 0..COLUMNS {
            let mut stage = playing(TWO_LAYERS, LayerPatch::default());
            stage.tab(tab);
            for (name, detents) in [("low", -100), ("high", 100)] {
                stage.input([Input::ValueTurn(column, detents); 4]);
                shot(ledger, format!("knob/{tab:02}/{column}/{name}"), &mut stage);
            }
        }
    }
}

fn lfos(ledger: &mut Ledger) {
    for (index, slot) in LFOS.into_iter().enumerate() {
        for synced in [false, true] {
            let mut layer = LayerPatch::default();
            set(&mut layer, slot, LfoParam::ClockSync, synced.into());
            set(&mut layer, slot, LfoParam::Rate, 1.37);
            set(&mut layer, slot, LfoParam::SyncDivision, 7.0);
            for wave in 0..5u8 {
                set(&mut layer, slot, LfoParam::Waveform, wave.into());
                let mut stage = playing(TWO_LAYERS, layer.clone());
                stage.tab(FIRST_LFO_TAB + index);
                let sync = if synced { "synced" } else { "free" };
                shot(ledger, format!("lfo/{index}/{sync}/{wave}"), &mut stage);
            }
        }
    }
}

fn effects(ledger: &mut Ledger) {
    let mut layer = LayerPatch::default();
    let mut effect = |name: String, values: [(EffectParam, f32); 4]| {
        for (param, value) in values {
            layer.set_param(ParamId::Effect(param), value);
        }
        let mut stage = playing(TWO_LAYERS, layer.clone());
        stage.tab(FX_TAB);
        shot(ledger, name, &mut stage);
    };
    for index in 0..=EffectType::HighPassFilter.index() {
        // The second knob is also the switch that tracks the keys.
        for (synced, tracking) in [(0.0, 0.3), (0.0, 0.8), (1.0, 0.3), (1.0, 0.8)] {
            effect(
                format!("effect/{index:02}/sync-{synced}/second-{tracking}"),
                [
                    (EffectParam::Type, index as f32),
                    (EffectParam::ClockSync, synced),
                    (EffectParam::Param1, 0.37),
                    (EffectParam::Param2, tracking),
                ],
            );
        }
    }
    for beat in 0..=10u8 {
        effect(
            format!("effect/beat/{beat:02}"),
            [
                (EffectParam::Type, 0.0),
                (EffectParam::ClockSync, 1.0),
                (EffectParam::Param1, f32::from(beat) / 10.0),
                (EffectParam::Param2, 0.5),
            ],
        );
    }
}

fn unison_and_glide(ledger: &mut Ledger) {
    let synths = [
        ("four", ONE_LAYER, LayerMode::Normal),
        ("six", TWO_LAYERS, LayerMode::Normal),
        ("three", TWO_LAYERS, LayerMode::Stack),
        (
            "sixteen",
            Instrument {
                voices: 16,
                layers: 1,
            },
            LayerMode::Normal,
        ),
    ];
    for (name, instrument, mode) in synths {
        let modes = (0..16).chain([UnisonMode::Chord.index()]);
        for unison in modes {
            let mut layer = LayerPatch::default();
            layer.set_param(ParamId::Voice(VoiceParam::UnisonMode), unison as f32);
            let mut stage = playing(instrument, layer);
            stage.mode = mode;
            stage.publish();
            stage.tab(UNISON_TAB);
            shot(ledger, format!("unison/{name}/{unison:02}"), &mut stage);
        }
    }
    let rates = [
        ("off", 0.0, 0.0),
        ("equal", 0.4, 0.4),
        ("different", 0.4, 0.8),
        ("one-off", 0.0, 1.0),
    ];
    for (name, first, second) in rates {
        let mut layer = LayerPatch::default();
        layer.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide), first);
        layer.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide), second);
        let mut stage = playing(TWO_LAYERS, layer);
        stage.tab(GLIDE_TAB);
        shot(ledger, format!("glide/{name}"), &mut stage);
    }
}

/// The controls that are no parameter of the patch, and the names of every
/// destination.
fn misc(ledger: &mut Ledger) {
    for channel in [0, 1, 9, 16, 40] {
        let mut stage = playing(TWO_LAYERS, LayerPatch::default());
        stage.panel.set_midi_channel(channel);
        stage.tab(MISC_TAB);
        shot(ledger, format!("misc/channel-{channel:02}"), &mut stage);
    }
    for gain in [0.0, 0.0001, 0.02, 0.25, 0.5, 0.99, 1.0] {
        let mut stage = playing(TWO_LAYERS, LayerPatch::default());
        stage.status.observe(GlobalParam::MasterVolume(gain));
        stage.sync();
        stage.tab(MISC_TAB);
        shot(ledger, format!("misc/master-{gain}"), &mut stage);
    }
    let mut stage = playing(TWO_LAYERS, LayerPatch::default());
    stage.tab(ENV3_TAB);
    for page in 0..ModDestination::COUNT.div_ceil(9) {
        let detents = if page == 0 { 4 } else { 9 };
        stage.input([Input::ValueTurn(0, detents)]);
        shot(ledger, format!("misc/destinations-{page}"), &mut stage);
    }
}

fn layers(ledger: &mut Ledger) {
    let mut stage = playing(TWO_LAYERS, LayerPatch::default());
    stage.open(Place::Layers);
    for mode in [LayerMode::Normal, LayerMode::Stack, LayerMode::Split] {
        for edit in [LayerId::A, LayerId::B] {
            (stage.mode, stage.edit) = (mode, edit);
            stage.publish();
            shot(ledger, format!("layers/{mode:?}/{edit:?}"), &mut stage);
        }
    }
    for split in [0, 1, 8, 61, 112, 119, 120] {
        stage.split = split;
        stage.publish();
        shot(ledger, format!("layers/split/{split:03}"), &mut stage);
    }
    for detents in [-100, 100] {
        stage.input([Input::ValueTurn(2, detents); 2]);
        shot(ledger, format!("layers/split/turned{detents}"), &mut stage);
    }
}

fn matrix(ledger: &mut Ledger) {
    let mut stage = playing(TWO_LAYERS, far_patch());
    stage.open(Place::Matrix);
    let last_free = MOD_MATRIX_FREE_SLOT_COUNT - 1;
    for row in [0, 3, last_free, last_free + 1, ROUTES - 1] {
        stage.input([Input::Turn(-20), Input::Turn(row as i8)]);
        shot(ledger, format!("matrix/row-{row:02}"), &mut stage);
        stage.push(0);
        shot(ledger, format!("matrix/row-{row:02}/switched"), &mut stage);
        stage.push(3);
        shot(ledger, format!("matrix/row-{row:02}/cleared"), &mut stage);
    }
    // Every source and destination by name, and amounts from end to end.
    let mut stage = playing(TWO_LAYERS, LayerPatch::default());
    stage.open(Place::Matrix);
    let count = ModSource::ALL.len().max(ModDestination::COUNT);
    for (page, first) in (0..count).step_by(MOD_MATRIX_FREE_SLOT_COUNT).enumerate() {
        for slot in 0..MOD_MATRIX_FREE_SLOT_COUNT {
            let at = first + slot;
            stage.layer.mod_matrix.set(
                ModRoute::Free(slot),
                at % 3 != 0,
                ModSource::from_index(at % ModSource::ALL.len()),
                ModDestination::from_index(at % ModDestination::COUNT),
                (at as f32 * 7.0 - 180.0) / 200.0,
            );
        }
        stage.publish();
        shot(ledger, format!("matrix/names-{page}"), &mut stage);
    }
    for (name, amount) in [("full", 1.0), ("empty", -1.0), ("zero", 0.0)] {
        for (row, slot) in stage.layer.mod_matrix.free_slots.iter_mut().enumerate() {
            slot.amount = amount;
            slot.enabled = row % 2 == 0;
        }
        stage.publish();
        shot(ledger, format!("matrix/amount-{name}"), &mut stage);
    }
}

fn sequencer(ledger: &mut Ledger) {
    let patterns = [
        ("none", None),
        ("empty", Some(Pattern::default())),
        ("lanes", Some(lanes(3, 16))),
        ("more-lanes-than-fit", Some(lanes(7, 40))),
        ("notes", Some(notes(3, 12))),
        ("many-notes", Some(notes(8, 64))),
    ];
    for (name, pattern) in patterns {
        let mut stage = playing(TWO_LAYERS, far_patch());
        stage.patterns =
            pattern.map(|pattern| PatternBank::from_patterns([pattern, lanes(1, 5)], 0));
        stage.publish();
        stage.open(Place::Sequencer);
        shot(ledger, format!("sequencer/{name}/stopped"), &mut stage);
        stage.input([Input::ValueTurn(3, 5)]);
        shot(ledger, format!("sequencer/{name}/step"), &mut stage);
        stage.input([Input::ValueTurn(3, 100)]);
        shot(ledger, format!("sequencer/{name}/last-step"), &mut stage);
        for (at, steps) in [
            ("start", [Some(0); 5]),
            ("apart", [Some(5), Some(17), None, Some(39), Some(2)]),
            ("nowhere", [None; 5]),
        ] {
            let running = true;
            stage.status.set_playback(Playback { running, steps });
            stage.sync();
            shot(ledger, format!("sequencer/{name}/playing-{at}"), &mut stage);
        }
        stage.input([Input::ValueTurn(2, 1)]);
        shot(ledger, format!("sequencer/{name}/second"), &mut stage);
    }
    for (column, name) in [(0, "bpm"), (1, "division")] {
        let mut stage = playing(TWO_LAYERS, LayerPatch::default());
        stage.open(Place::Sequencer);
        for (end, detents) in [("low", -100), ("high", 100)] {
            stage.input([Input::ValueTurn(column, detents); 4]);
            shot(ledger, format!("sequencer/{name}/{end}"), &mut stage);
        }
    }
}

fn patches(ledger: &mut Ledger) {
    for actions in [false, true] {
        let new = || {
            let mut panel = Panel::new("TEST", TWO_LAYERS);
            if actions {
                panel = panel.with_program_actions();
            }
            let mut stage = Stage::with(panel, TWO_LAYERS);
            stage.open(Place::Patches);
            stage
        };
        let prefix = if actions { "patches+" } else { "patches" };
        for bank in 0..=8u8 {
            let mut stage = new();
            stage.status.set_program(2, 5);
            stage.sync();
            stage.input([Input::ValueTurn(0, bank as i8)]);
            shot(ledger, format!("{prefix}/bank-{bank}/top"), &mut stage);
            stage.input([Input::Turn(64)]);
            shot(ledger, format!("{prefix}/bank-{bank}/middle"), &mut stage);
            stage.input([Input::Turn(120); 9]);
            shot(ledger, format!("{prefix}/bank-{bank}/end"), &mut stage);
        }

        let mut stage = new();
        stage.panel.forget_name(7, 127);
        let picture = stage.picture_as_it_is();
        ledger.check(format!("{prefix}/no-names"), hash_of(&picture), &picture);
        for (name, inputs) in [("on-it", 1), ("beside-it", 2)] {
            stage.input([Input::Turn(-9), Input::Turn(inputs)]);
            stage.status.set_program(0, 1);
            stage.sync();
            shot(ledger, format!("{prefix}/loaded/{name}"), &mut stage);
            stage.status.mark_edited();
            stage.sync();
            shot(ledger, format!("{prefix}/edited/{name}"), &mut stage);
        }
        stage.status.clear_program();
        stage.sync();
        shot(ledger, format!("{prefix}/not-stored"), &mut stage);
        stage.push(1);
        shot(ledger, format!("{prefix}/question"), &mut stage);
        stage.input([Input::Turn(0), Input::Turn(40)]);
        stage.push(1);
        shot(ledger, format!("{prefix}/question-again"), &mut stage);
        stage.push(1);
        stage.push(3);
        shot(ledger, format!("{prefix}/playing"), &mut stage);
    }
}

fn menus(ledger: &mut Ledger) {
    let one: &[Place] = &[
        Place::Patches,
        Place::Parameters,
        Place::Matrix,
        Place::Sequencer,
    ];
    let two: &[Place] = &[
        Place::Patches,
        Place::Layers,
        Place::Parameters,
        Place::Matrix,
        Place::Sequencer,
    ];
    for (name, instrument, places) in [("one", ONE_LAYER, one), ("two", TWO_LAYERS, two)] {
        for (row, &place) in places.iter().enumerate() {
            let mut stage = playing(instrument, far_patch());
            stage.open(place);
            shot(ledger, format!("view/{name}/{place:?}"), &mut stage);
            stage.open_menu();
            shot(ledger, format!("menu/{name}/{place:?}"), &mut stage);
            stage.input([Input::Turn(-9), Input::Turn(row as i8)]);
            shot(ledger, format!("menu/{name}/{place:?}/moved"), &mut stage);
        }
    }
}

fn status_bar(ledger: &mut Ledger) {
    // Each meter has 16 segments, 3 dB apiece.
    for level in 0..=16u8 {
        let mut stage = Stage::new(ONE_LAYER);
        let peak = 0.0041 * 1.4125f32.powi(level.into());
        stage.status.add_output(&[(peak, -1.0), (0.0, peak)]);
        bar(ledger, format!("bar/level-{level:02}"), &mut stage);
        bar(ledger, format!("bar/level-{level:02}/falling"), &mut stage);
    }
    for load in [0, 9, 79, 80, 94, 95, 100, 255] {
        let mut stage = Stage::new(ONE_LAYER);
        stage.status.add_load(load, 100);
        // The worst of a window is shown at its end.
        let bars: Vec<_> = (0..15).filter_map(|_| stage.bar()).collect();
        let picture = bars.last().unwrap();
        ledger.check(format!("bar/load-{load:03}"), hash_of(picture), picture);
    }
    for (name, set_up) in STATES {
        let mut stage = Stage::new(TWO_LAYERS);
        set_up(&mut stage);
        bar(ledger, format!("bar/{name}"), &mut stage);
    }
    for (name, title, voices) in [
        ("none", "", 1),
        ("short", "Micro 1", 1),
        ("long", "Micro 16", 16),
        ("over", "A long title", 40),
    ] {
        let instrument = Instrument { voices, layers: 2 };
        let mut stage = Stage::with(Panel::new(title, instrument), instrument);
        stage.status.set_voices(voices);
        stage.status.set_voice_mask(0xA5A5_A5A5);
        bar(ledger, format!("bar/title-{name}"), &mut stage);
    }
    // Only up to step 31 is quiet enough to be shown, in place of the meters.
    let gains = (0..=33)
        .map(|step| (format!("step-{step:02}"), master_volume_from_step(step)))
        .chain(
            [0.00003, 0.0009, 0.013, 0.0601, 0.0608, 0.0635].map(|gain| (gain.to_string(), gain)),
        );
    for (name, gain) in gains {
        let mut stage = Stage::new(ONE_LAYER);
        stage.status.observe(GlobalParam::MasterVolume(gain));
        bar(ledger, format!("bar/volume-{name}"), &mut stage);
    }
}

type Change = fn(&mut Stage);

const STATES: [(&str, Change); 8] = [
    ("streaming", |stage| stage.status.set_audio_streaming(true)),
    ("connected", |stage| stage.status.set_midi_connected(true)),
    ("receiving", |stage| {
        stage.status.set_midi_connected(true);
        stage.status.midi_activity();
    }),
    ("receiving-unconnected", |stage| {
        stage.status.midi_activity();
    }),
    ("playing", |stage| {
        let running = true;
        let steps = [None; 5];
        stage.status.set_playback(Playback { running, steps });
    }),
    ("some-voices", |stage| {
        stage.status.set_voices(3);
        stage.status.set_voice_mask(0b10_0110);
    }),
    ("layer-b", |stage| {
        stage.edit = LayerId::B;
        stage.publish();
    }),
    ("everything", |stage| {
        stage.status.set_audio_streaming(true);
        stage.status.set_midi_connected(true);
        stage.status.midi_activity();
        stage.status.set_voices(200);
        stage.status.set_voice_mask(u32::MAX);
        stage.status.add_output(&[(2.0, 2.0)]);
        stage.edit = LayerId::B;
        stage.publish();
    }),
];

fn shot(ledger: &mut Ledger, name: String, stage: &mut Stage) {
    let picture = stage.picture();
    ledger.check(name, hash_of(&picture), &picture);
}

fn bar(ledger: &mut Ledger, name: String, stage: &mut Stage) {
    // A bar that has not changed has no picture, which is worth a line too.
    let picture = stage.bar().unwrap_or_default();
    ledger.check(name, hash_of(&picture), &picture);
}

/// A panel on the parameters of a synth that plays `layer`.
fn playing(instrument: Instrument, layer: LayerPatch) -> Stage {
    let mut stage = Stage::new(instrument);
    stage.layer = layer;
    stage.publish();
    stage
}

fn set(layer: &mut LayerPatch, slot: LfoSlot, param: LfoParam, value: f32) {
    layer.set_param(ParamId::Lfo(slot, param), value);
}

/// Every parameter away from the init patch.
pub fn far_patch() -> LayerPatch {
    let mut layer = LayerPatch::default();
    let init = LayerPatch::default();
    init.for_each_param(|id, value| {
        let spec = id.spec();
        let far = match spec.kind {
            ParamKind::Toggle => 1.0 - value,
            ParamKind::Choice { count, .. } => (count - 1 - count / 4) as f32,
            ParamKind::Continuous(_) => {
                let share = if (value - spec.min) / (spec.max - spec.min) > 0.5 {
                    0.23
                } else {
                    0.77
                };
                spec.min + share * (spec.max - spec.min)
            }
        };
        layer.set_param(id, far);
    });
    for (slot, amount) in [(0, 0.5), (1, -0.25), (4, 1.0), (7, -1.0)] {
        layer.mod_matrix.set(
            ModRoute::Free(slot),
            slot != 4,
            ModSource::from_index(5 + slot),
            ModDestination::from_index(10 + 3 * slot),
            amount,
        );
    }
    for (index, source) in DedicatedModSource::ALL.into_iter().enumerate() {
        layer.mod_matrix.set(
            ModRoute::Dedicated(source),
            index % 2 == 0,
            source.source(),
            ModDestination::from_index(1 + 9 * index),
            0.3 - 0.2 * index as f32,
        );
    }
    layer
}

/// A gate and `count` rows that move something.
fn lanes(count: usize, steps: u8) -> Pattern {
    let mut pattern = Pattern::default();
    let gate = RowSettings {
        kind: RowKind::Gate,
        step_count: steps,
        ..RowSettings::default()
    };
    let row = insert(&mut pattern, gate);
    for (step, value) in pattern.rows[row].note_steps_mut().iter_mut().enumerate() {
        value.on = step % 5 != 3;
    }
    for lane in 0..count {
        let target = match lane {
            1 => ParamTarget::Off,
            _ => ParamTarget::Destination(ModDestination::from_index(10 + 7 * lane).into()),
        };
        let settings = RowSettings {
            step_count: steps.saturating_sub(3 * lane as u8).max(2),
            ..RowSettings::for_param(ParamSettings {
                target,
                ..ParamSettings::default()
            })
        };
        let row = insert(&mut pattern, settings);
        for (step, value) in pattern.rows[row].param_steps_mut().iter_mut().enumerate() {
            value.on = (step + lane) % 6 != 5;
            value.value = Percent::from_percent(((step * 13 + lane * 29) % 101) as f32);
        }
    }
    pattern
}

fn notes(count: usize, steps: u8) -> Pattern {
    let mut pattern = Pattern::default();
    for lane in 0..count {
        let settings = RowSettings {
            step_count: steps,
            muted: lane == 2,
            ..RowSettings::for_note(30 + 9 * lane as u8)
        };
        let row = insert(&mut pattern, settings);
        for (step, value) in pattern.rows[row].note_steps_mut().iter_mut().enumerate() {
            value.on = (step * 7 + lane) % 3 != 0;
            value.pitch = (step % 11) as i8 - 5;
        }
    }
    pattern
}

fn insert(pattern: &mut Pattern, settings: RowSettings) -> usize {
    let row = pattern.rows.len();
    let taken = pattern.apply(PatternEdit::InsertRow {
        row: row as u8,
        settings,
    });
    assert!(taken, "no room for row {row}");
    row
}
