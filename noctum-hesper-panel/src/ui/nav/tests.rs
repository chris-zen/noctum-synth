extern crate std;

use std::collections::BTreeSet;

use noctum_core::sequencer::{
    BankEdit, ParamSettings, ParamTarget, Pattern, PatternBank, PatternEdit, Percent, RowKind,
    RowSettings,
};
use noctum_hesper::instrument::{
    AuxEnvParam, ControlMessage, DedicatedModSource, EffectParam, EnvId, EnvParam, FilterParam,
    GlobalParam, HesperParam, LayerId, LayerMode, LayerParam, LayerPatch, LayerTarget, LfoParam,
    LfoSlot, ModDestination, ModMatrixSlot, ModRoute, ModSource, ModulationParam, OscParam,
    OscSlot, ParamId, PatchName, TransportCommand, VoiceParam,
};

use crate::ui::{
    examples::EXAMPLES,
    mirror::Snapshot,
    nav::{
        Action, Buffers, Input, Instrument, Loaded,
        pages::PAGE_COUNT,
        testing::{Nav, ViewId},
    },
    pattern::{PatternCopy, Playback},
    testing::{UNTOUCHED, WIDTH, pixels},
    views::{Screen, frame::View, sequencer::Shown, status_bar::STATUS_BAR_HEIGHT},
    widgets::{COLUMNS, column::Widget},
};

/// A Micro 6.
const TWO_LAYERS: Instrument = Instrument {
    voices: 6,
    layers: 2,
};
const ONE_LAYER: Instrument = Instrument {
    voices: 4,
    layers: 1,
};
/// The views in menu order with two layers.
const PATCHES: usize = 0;
const LAYERS: usize = 1;
const PARAMETERS: usize = 2;
const MOD_MATRIX: usize = 3;
const SEQUENCER: usize = 4;
const UNISON_TAB: i8 = 3;
const LFO1_TAB: i8 = 13;
const FX_TAB: i8 = 17;

#[test]
fn walking_to_an_approved_screen_draws_it() {
    let tab = |tab: i8| std::vec![Input::Turn(tab)];
    let push = |column| [Input::ValuePress(column), Input::ValueRelease(column)];
    let open = |view| {
        let mut inputs = menu();
        inputs.extend([
            Input::Turn(-5),
            Input::Turn(view as i8),
            Input::Press,
            Input::Release,
        ]);
        inputs
    };
    let then = |mut inputs: std::vec::Vec<Input>, more: &[Input]| {
        inputs.extend_from_slice(more);
        inputs
    };
    // The cutoff, envelope time and free LFO rate knobs follow the synth's
    // curves, not the mockup's, so their screens are not here.
    let screens = [
        ("patches", then(open(PATCHES), &[Input::Turn(2)])),
        ("layers", then(open(LAYERS), &[Input::ValueTurn(0, 2)])),
        ("parameters-osc1", tab(0)),
        ("parameters-osc-all", tab(2)),
        ("parameters-unison", tab(UNISON_TAB)),
        ("parameters-glide", tab(4)),
        ("parameters-amp", tab(8)),
        ("parameters-env3", tab(11)),
        (
            "parameters-lfo1-synced",
            then(then(tab(LFO1_TAB), &push(0)), &[Input::ValueTurn(2, -2)]),
        ),
        ("parameters-fx-reverb", tab(FX_TAB)),
        (
            "parameters-fx-delay",
            then(then(tab(FX_TAB), &[Input::ValueTurn(0, -8)]), &push(1)),
        ),
        ("parameters-misc", tab(19)),
        ("sequencer-lanes", open(SEQUENCER)),
        (
            "sequencer-notes",
            then(then(open(SEQUENCER), &[Input::ValueTurn(2, 1)]), &push(2)),
        ),
        ("view-menu", menu()),
    ];
    for (name, inputs) in screens {
        let mut nav = approved_synth();
        for input in inputs {
            nav.handle(input);
            give_names(&mut nav);
            if name == "sequencer-notes" {
                // The synth takes the pattern that was chosen.
                nav.ui_mut()
                    .sequencer
                    .sync(&pattern_copy(&note_pattern(), 1));
            }
        }
        let example = EXAMPLES
            .iter()
            .find(|example| example.name == name)
            .unwrap();
        let mut buffers = Buffers::default();
        let drawn = pixels(&nav.frame(&mut buffers));
        let wrong = drawn
            .iter()
            .zip(pixels(&example.frame))
            .position(|(&drawn, approved)| drawn != approved)
            .map(|at| (at % WIDTH, at / WIDTH));
        assert_eq!(wrong, None, "{name}: first different pixel");
    }
}

#[test]
fn every_view_and_tab_draws_over_the_whole_screen() {
    let mut nav = approved_synth();
    let mut seen = BTreeSet::new();
    let mut check = |nav: &mut Nav| {
        give_names(nav);
        let mut buffers = Buffers::default();
        let screen = pixels(&nav.frame(&mut buffers));
        let body = &screen[WIDTH * STATUS_BAR_HEIGHT as usize..];
        assert!(!body.contains(&UNTOUCHED));
        seen.insert((nav.view() as u8, nav.tab()));
    };
    for _ in 0..PAGE_COUNT {
        check(&mut nav);
        nav.handle(Input::Turn(1));
    }
    for view in [PATCHES, LAYERS, MOD_MATRIX, SEQUENCER] {
        open(&mut nav, view);
        check(&mut nav);
    }
    for tab in 0..PAGE_COUNT {
        assert!(seen.contains(&(ViewId::Parameters as u8, tab)), "tab {tab}");
    }
    assert!(seen.contains(&(ViewId::Sequencer as u8, 0)));
    assert!(seen.contains(&(ViewId::Patches as u8, 0)));
    assert!(seen.contains(&(ViewId::Layers as u8, 0)));
    assert!(seen.contains(&(ViewId::Modulation as u8, 0)));
}

#[test]
fn turning_a_knob_asks_the_synth_to_set_the_parameter() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.handle(Input::ValueTurn(0, 3));
    let pitch = LayerPatch::default().osc1.frequency + 3.0;
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == ControlMessage::edit_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch), pitch)
    ));

    // At the end of its range a knob asks for nothing.
    nav.handle(Input::ValueTurn(0, 127));
    actions(&mut nav);
    nav.handle(Input::ValueTurn(0, 1));
    assert!(actions(&mut nav).is_empty());
}

#[test]
fn spinning_covers_more_and_pushing_turns_finely() {
    let mut nav = Nav::new(TWO_LAYERS);
    let mut pitch = |inputs: &[Input]| {
        for &input in inputs {
            nav.handle(input);
        }
        match actions(&mut nav)[..] {
            [Action::Control(ControlMessage::SetParam { value, .. })] => value,
            _ => panic!("one parameter should have been set"),
        }
    };
    let start = LayerPatch::default().osc1.frequency;
    assert_eq!(pitch(&[Input::ValueSpin(0, 1, 5)]), start + 5.0);
    // Pushed, a detent is one step however fast, and the push does nothing else.
    let fine = [
        Input::ValuePress(0),
        Input::ValueSpin(0, -1, 5),
        Input::ValueRelease(0),
    ];
    assert_eq!(pitch(&fine), start + 4.0);
}

#[test]
fn both_glides_are_set_by_one_knob() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.handle(Input::Turn(4));
    nav.handle(Input::ValueTurn(3, 1));
    assert_eq!(actions(&mut nav).len(), 2);
}

#[test]
fn what_the_synth_plays_replaces_what_is_shown() {
    let mut nav = Nav::new(TWO_LAYERS);
    let mut layer = LayerPatch::default();
    layer.osc1.frequency = 40.0;
    nav.sync(&snapshot(layer));
    assert_eq!(knob_text(&nav, 0), "40");
    // Synced values are not sent back.
    nav.handle(Input::Turn(1));
    assert!(actions(&mut nav).is_empty());
}

#[test]
fn the_matrix_shows_the_routes_of_the_program() {
    let mut layer = LayerPatch::default();
    layer.set_modulation(
        ModRoute::Free(1),
        true,
        ModSource::ExpressionPedal,
        ModDestination::FilterCutoff,
        -0.12,
    );
    layer.set_modulation(
        ModRoute::Dedicated(DedicatedModSource::Footswitch),
        false,
        ModSource::Off,
        ModDestination::Vca,
        0.5,
    );
    let mut nav = on_the_matrix(layer);

    let (top, cursor, rows) = routes(&nav);
    assert_eq!((top, cursor), (0, 0));
    assert_eq!(rows[0], "Off > Off 0 % off");
    assert_eq!(rows[1], "Exp Pedal > Filter Cutoff -12 % on");
    assert_eq!(rows[8], "Mod Wheel > Off 0 % off");

    nav.handle(Input::Turn(127));
    let (top, cursor, rows) = routes(&nav);
    assert_eq!((top, cursor), (3, 12));
    assert_eq!(rows.last().unwrap(), "Footswitch > VCA +50 % off");
    nav.handle(Input::Turn(-128));
    assert_eq!(routes(&nav).1, 0);
    assert!(actions(&mut nav).is_empty());
}

#[test]
fn each_column_sets_one_field_of_the_route_under_the_cursor() {
    let mut nav = on_the_matrix(LayerPatch::default());
    nav.handle(Input::Turn(2));
    nav.handle(Input::ValueTurn(0, 5));
    nav.handle(Input::ValueTurn(1, 10));
    nav.handle(Input::ValueTurn(2, -12));
    nav.handle(Input::ValueTurn(3, 1));

    let sent = actions(&mut nav);
    for (action, parameter) in sent.iter().zip([
        ModulationParam::Source(ModSource::Lfo1),
        ModulationParam::Destination(ModDestination::FilterCutoff),
        ModulationParam::Amount(-0.12),
    ]) {
        let expected = parameter.message(LayerTarget::Edit, ModRoute::Free(2));
        assert!(matches!(action, Action::Control(message) if *message == expected));
    }
    assert_eq!(sent.len(), 3);
    assert_eq!(routes(&nav).2[2], "LFO 1 > Filter Cutoff -12 % on");

    // At the end of its range a column asks for nothing.
    nav.handle(Input::ValueTurn(2, -128));
    actions(&mut nav);
    nav.handle(Input::ValueTurn(2, -1));
    assert!(actions(&mut nav).is_empty());
    assert_eq!(routes(&nav).2[2], "LFO 1 > Filter Cutoff -100 % on");
}

#[test]
fn a_fixed_source_cannot_be_changed() {
    let mut nav = on_the_matrix(LayerPatch::default());
    nav.handle(Input::Turn(8));
    nav.handle(Input::ValueTurn(0, 3));
    assert!(actions(&mut nav).is_empty());
    nav.handle(Input::ValueTurn(1, 10));
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == ModulationParam::Destination(ModDestination::FilterCutoff).message(LayerTarget::Edit, ModRoute::Dedicated(DedicatedModSource::ModWheel))
    ));
    // The list has scrolled by 3.
    assert_eq!(routes(&nav).2[5], "Mod Wheel > Filter Cutoff 0 % on");
}

#[test]
fn the_first_push_switches_a_route_and_the_last_clears_it() {
    let mut layer = LayerPatch::default();
    let route = ModRoute::Free(0);
    layer.set_modulation(
        route,
        true,
        ModSource::Lfo1,
        ModDestination::FilterCutoff,
        0.5,
    );
    let mut nav = on_the_matrix(layer);

    push(&mut nav, 0);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == ControlMessage::SetModulation { target: LayerTarget::Edit, slot: ModRoute::Free(0).slot(), route: ModMatrixSlot { enabled: false, source: ModSource::Lfo1, destination: ModDestination::FilterCutoff, amount: 0.5 }.into() }
    ));
    assert_eq!(routes(&nav).2[0], "LFO 1 > Filter Cutoff +50 % off");
    // A new amount leaves it off.
    nav.handle(Input::ValueTurn(2, 1));
    assert_eq!(routes(&nav).2[0], "LFO 1 > Filter Cutoff +51 % off");
    push(&mut nav, 0);
    assert_eq!(routes(&nav).2[0], "LFO 1 > Filter Cutoff +51 % on");
    actions(&mut nav);

    push(&mut nav, 1);
    push(&mut nav, 2);
    assert!(actions(&mut nav).is_empty());

    push(&mut nav, 3);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == ControlMessage::SetModulation { target: LayerTarget::Edit, slot: 0, route: ModMatrixSlot::default().into() }
    ));
    assert_eq!(routes(&nav).2[0], "Off > Off 0 % off");
    // An empty route has nothing to switch on.
    push(&mut nav, 0);
    assert!(actions(&mut nav).is_empty());
}

#[test]
fn pushing_on_a_patch_loads_it() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, PATCHES);
    nav.handle(Input::ValueTurn(0, 2));
    nav.handle(Input::Turn(5));
    nav.handle(Input::Press);
    nav.handle(Input::Release);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Load {
            bank: 1,
            program: 5
        }]
    ));
}

#[test]
fn saving_waits_for_the_second_encoder_to_confirm() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.set_program_actions(true);
    open(&mut nav, PATCHES);
    nav.handle(Input::ValueTurn(0, 2));
    nav.handle(Input::Turn(5));

    // Asking changes nothing yet.
    push(&mut nav, 1);
    assert!(actions(&mut nav).is_empty());
    assert!(nav.is_asking_to_save());
    // The same push answers.
    push(&mut nav, 1);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Save {
            bank: 1,
            program: 5
        }]
    ));
    assert!(!nav.is_asking_to_save());
}

#[test]
fn anything_but_the_second_encoder_cancels_a_save() {
    for cancel in [
        std::vec![Input::ValuePress(0), Input::ValueRelease(0)],
        std::vec![Input::ValuePress(2), Input::ValueRelease(2)],
        std::vec![Input::Turn(1)],
        std::vec![Input::ValueTurn(0, 1)],
        std::vec![Input::Press, Input::Release],
    ] {
        let mut nav = Nav::new(TWO_LAYERS);
        nav.set_program_actions(true);
        open(&mut nav, PATCHES);
        push(&mut nav, 1);
        assert!(nav.is_asking_to_save());
        for input in cancel {
            nav.handle(input);
        }
        assert!(!nav.is_asking_to_save());
        assert!(actions(&mut nav).is_empty());
        // Nothing was left pending: a push asks again.
        push(&mut nav, 1);
        assert!(nav.is_asking_to_save());
    }
}

#[test]
fn the_third_encoder_starts_again_from_the_init_patch() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.set_program_actions(true);
    open(&mut nav, PATCHES);
    push(&mut nav, 2);
    assert!(matches!(actions(&mut nav)[..], [Action::Init]));
    assert!(!nav.is_asking_to_save());
}

#[test]
fn a_host_without_a_store_has_no_save_or_init() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, PATCHES);
    push(&mut nav, 1);
    push(&mut nav, 2);
    assert!(actions(&mut nav).is_empty());
    assert!(!nav.is_asking_to_save());
}

#[test]
fn the_midi_channel_of_the_parameters_follows_the_host_and_asks_it() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, PARAMETERS);
    nav.handle(Input::Turn(i8::MAX));
    assert_eq!(nav.tab(), PAGE_COUNT - 1, "MISC is the last tab");
    // A host with no channel to choose leaves the knob alone.
    nav.handle(Input::ValueTurn(1, 1));
    assert!(actions(&mut nav).is_empty());

    assert!(nav.set_midi_channel(Some(0)));
    assert!(!nav.set_midi_channel(Some(0)));
    nav.handle(Input::ValueTurn(1, 1));
    nav.handle(Input::ValueTurn(1, 1));
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::MidiChannel(1), Action::MidiChannel(2)]
    ));
    // The ends hold.
    nav.handle(Input::ValueTurn(1, 100));
    nav.handle(Input::ValueTurn(1, 1));
    assert!(matches!(actions(&mut nav)[..], [Action::MidiChannel(16)]));
    nav.handle(Input::ValueTurn(1, -100));
    assert!(matches!(actions(&mut nav)[..], [Action::MidiChannel(0)]));
}

#[test]
fn the_master_knob_sends_the_gain_on_the_audio_curve() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, PARAMETERS);
    nav.handle(Input::Turn(i8::MAX));
    // It starts at full.
    nav.handle(Input::ValueTurn(2, 1));
    assert!(actions(&mut nav).is_empty());

    nav.handle(Input::ValueTurn(2, -63));
    let gain = (64.0f32 / 127.0) * (64.0 / 127.0);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == GlobalParam::MasterVolume(gain).into()
    ));
    nav.handle(Input::ValueTurn(2, -100));
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == GlobalParam::MasterVolume(0.0).into()
    ));
}

#[test]
fn the_master_knob_follows_a_new_report_and_not_an_old_one() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, PARAMETERS);
    nav.handle(Input::Turn(i8::MAX));
    nav.handle(Input::ValueTurn(2, -10));
    actions(&mut nav);
    // The synth has not taken the turn yet.
    assert!(!nav.set_master_volume(1.0));
    // MIDI then turns it to the middle, and the next turn starts from there.
    assert!(nav.set_master_volume((64.0 / 127.0) * (64.0 / 127.0)));
    nav.handle(Input::ValueTurn(2, 1));
    let gain = (65.0f32 / 127.0) * (65.0 / 127.0);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(message)] if message == GlobalParam::MasterVolume(gain).into()
    ));
}

#[test]
fn with_autoload_on_moving_the_cursor_loads_the_program_it_lands_on() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.set_program_actions(true);
    open(&mut nav, PATCHES);
    // Off: the cursor moves and nothing loads.
    nav.handle(Input::Turn(2));
    assert!(actions(&mut nav).is_empty());

    assert!(nav.set_autoload(true));
    assert!(!nav.set_autoload(true));
    nav.handle(Input::Turn(1));
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Load {
            bank: 0,
            program: 3
        }]
    ));
    // A fast turn loads where it ends, once.
    nav.handle(Input::Turn(5));
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Load {
            bank: 0,
            program: 8
        }]
    ));
    // The end of the list holds, and then there is nothing new to load.
    nav.handle(Input::ValueTurn(0, 9));
    nav.handle(Input::Turn(-1));
    assert!(actions(&mut nav).is_empty());
    // Changing the bank filter loads nothing by itself.
    nav.handle(Input::ValueTurn(0, 1));
    assert!(actions(&mut nav).is_empty());

    nav.set_autoload(false);
    nav.handle(Input::Turn(1));
    assert!(actions(&mut nav).is_empty());
}

#[test]
fn the_bank_filter_can_be_read_and_set_by_the_host() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, PATCHES);
    assert_eq!(nav.bank_filter(), 0);
    nav.handle(Input::ValueTurn(0, 3));
    assert_eq!(nav.bank_filter(), 3);

    assert!(nav.set_bank_filter(5));
    assert!(!nav.set_bank_filter(5));
    assert_eq!(nav.bank_filter(), 5);
    // Nothing but 0 to 8 is a bank.
    assert!(nav.set_bank_filter(200));
    assert_eq!(nav.bank_filter(), 0);
}

#[test]
fn the_fourth_encoder_of_the_patches_starts_and_stops_the_sequencer() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.set_program_actions(true);
    open(&mut nav, PATCHES);
    push(&mut nav, 3);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(ControlMessage::RunSequencer {
            command: TransportCommand::Start,
            ..
        })]
    ));
    push(&mut nav, 3);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(ControlMessage::RunSequencer {
            command: TransportCommand::Stop,
            ..
        })]
    ));
    // What the synth says wins: it was running already.
    nav.set_playback(Playback {
        running: true,
        ..Playback::default()
    });
    push(&mut nav, 3);
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(ControlMessage::RunSequencer {
            command: TransportCommand::Stop,
            ..
        })]
    ));
}

#[test]
fn the_transport_input_works_in_every_view() {
    let mut nav = Nav::new(TWO_LAYERS);
    for view in [PATCHES, LAYERS, PARAMETERS, MOD_MATRIX, SEQUENCER] {
        open(&mut nav, view);
        nav.handle(Input::Transport);
        assert!(matches!(
            actions(&mut nav)[..],
            [Action::Control(ControlMessage::RunSequencer { .. })]
        ));
    }
}

#[test]
fn names_are_asked_for_until_every_row_has_one() {
    let mut nav = Nav::new(TWO_LAYERS);
    assert_eq!(nav.missing_name(), None);
    open(&mut nav, PATCHES);
    assert_eq!(nav.missing_name(), Some((0, 0)));
    give_names(&mut nav);
    assert_eq!(nav.missing_name(), None);
    // Scrolling asks for the rows that come into view.
    for _ in 0..30 {
        nav.handle(Input::Turn(1));
        give_names(&mut nav);
    }
    assert_eq!(nav.missing_name(), None);
}

#[test]
fn layer_edits_and_the_pattern_chosen_reach_the_synth() {
    let mut nav = Nav::new(TWO_LAYERS);
    open(&mut nav, LAYERS);
    nav.handle(Input::ValueTurn(0, 1));
    nav.handle(Input::ValueTurn(1, 1));
    assert!(matches!(
        actions(&mut nav)[..],
        [
            Action::Control(mode),
            Action::Control(edit),
        ] if mode == GlobalParam::LayerMode(LayerMode::Stack).into()
            && edit == ControlMessage::SetEditLayer(LayerId::B.into())
    ));

    nav.ui_mut()
        .sequencer
        .sync(&pattern_copy(&note_pattern(), 0));
    open(&mut nav, SEQUENCER);
    nav.handle(Input::ValueTurn(2, 9));
    assert!(matches!(
        actions(&mut nav)[..],
        [Action::Control(ControlMessage::EditPattern {
            edit: BankEdit::Select {
                pattern: 1,
                now: false,
            },
            ..
        })]
    ));
    nav.handle(Input::ValueTurn(2, 1));
    assert!(actions(&mut nav).is_empty(), "there is no other pattern");
}

#[test]
fn the_sequencer_shows_the_step_that_plays_and_its_sixteen() {
    let mut nav = Nav::new(TWO_LAYERS);
    let mut pattern = note_pattern();
    pattern.rows[0].settings.step_count = 40;
    pattern.rows[0].note_steps_mut()[37].on = true;
    nav.ui_mut().sequencer.sync(&pattern_copy(&pattern, 0));
    open(&mut nav, SEQUENCER);
    let shown = |nav: &Nav| {
        let mut buffers = Buffers::default();
        let View::Own(Screen::Sequencer(view)) = nav.frame(&mut buffers).view else {
            panic!("not the sequencer");
        };
        let Shown::Notes {
            notes,
            length,
            position,
        } = view.shown
        else {
            panic!("no notes");
        };
        (notes[5].len(), length, position)
    };
    assert_eq!(shown(&nav), (1, 40, 0));
    nav.handle(Input::ValueTurn(3, 21));
    assert_eq!(shown(&nav), (0, 24, 5));

    let mut playback = Playback {
        running: true,
        ..Playback::default()
    };
    playback.steps[0] = Some(36);
    nav.set_playback(playback);
    assert_eq!(shown(&nav), (1, 8, 4));
    // A shorter pattern takes its place.
    nav.ui_mut()
        .sequencer
        .sync(&pattern_copy(&gated_pattern(), 0));
    pixels(&nav.frame(&mut Buffers::default()));
}

#[test]
fn the_browser_says_whether_the_program_playing_was_edited() {
    let mut nav = Nav::new(TWO_LAYERS);
    let loaded = |count, program, edited| Loaded {
        count,
        program,
        edited,
    };
    assert!(nav.set_loaded(loaded(1, Some((0, 0)), false)));
    open(&mut nav, PATCHES);
    let as_stored = pixels(&nav.frame(&mut Buffers::default()));

    assert!(nav.set_loaded(loaded(1, Some((0, 0)), true)));
    let edited = pixels(&nav.frame(&mut Buffers::default()));
    assert_ne!(edited, as_stored);

    // Loading the same program again forgets the edit.
    assert!(nav.set_loaded(loaded(2, Some((0, 0)), false)));
    assert_eq!(pixels(&nav.frame(&mut Buffers::default())), as_stored);

    // A MIDI edit buffer leaves no program marked.
    assert!(nav.set_loaded(loaded(3, None, false)));
    let unmarked = pixels(&nav.frame(&mut Buffers::default()));
    assert_ne!(unmarked, as_stored);
    assert_ne!(unmarked, edited);
}

#[test]
fn every_knob_turns_to_both_ends() {
    for tab in 0..PAGE_COUNT {
        for column in 0..COLUMNS {
            let mut nav = Nav::new(TWO_LAYERS);
            nav.handle(Input::Turn(tab as i8));
            for detents in [-1, 1] {
                for _ in 0..200 {
                    nav.handle(Input::ValueTurn(column, detents));
                }
                let mut buffers = Buffers::default();
                pixels(&nav.frame(&mut buffers));
            }
        }
    }
}

#[test]
fn a_knob_moves_both_ways_and_stops_at_its_ends() {
    let mut nav = Nav::new(TWO_LAYERS);
    // Osc 1 frequency, fine tune and shape mod.
    for (column, low, high) in [(0, "0", "120"), (1, "-50 ct", "+50 ct"), (3, "0 %", "99 %")] {
        for _ in 0..200 {
            nav.handle(Input::ValueTurn(column, -1));
        }
        assert_eq!(knob_text(&nav, column), low);
        for _ in 0..200 {
            nav.handle(Input::ValueTurn(column, 1));
        }
        assert_eq!(knob_text(&nav, column), high);
    }
}

#[test]
fn frequencies_and_times_keep_moving_from_end_to_end() {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.handle(Input::Turn(5));
    for _ in 0..100 {
        nav.handle(Input::ValueTurn(0, -1));
    }
    assert_eq!(knob_text(&nav, 0), "2 Hz");
    for _ in 0..100 {
        nav.handle(Input::ValueTurn(0, 1));
    }
    assert_eq!(knob_text(&nav, 0), "26.6 kHz");

    let mut nav = Nav::new(TWO_LAYERS);
    nav.handle(Input::Turn(10));
    for _ in 0..100 {
        nav.handle(Input::ValueTurn(0, -1));
    }
    assert_eq!(knob_text(&nav, 0), "1 ms");
}

#[test]
fn a_switch_flips_on_release_only_if_its_encoder_was_not_turned() {
    let mut nav = Nav::new(TWO_LAYERS);
    assert!(switch_is_on(&nav, 1));

    nav.handle(Input::ValuePress(1));
    assert!(switch_is_on(&nav, 1));
    nav.handle(Input::ValueRelease(1));
    assert!(!switch_is_on(&nav, 1));

    nav.handle(Input::ValuePress(1));
    nav.handle(Input::ValueTurn(1, 1));
    nav.handle(Input::ValueRelease(1));
    assert!(!switch_is_on(&nav, 1));
    assert_eq!(knob_text(&nav, 1), "+1 ct");
}

#[test]
fn holding_the_control_encoder_opens_the_menu_of_views() {
    let mut nav = Nav::new(TWO_LAYERS);
    for input in menu() {
        nav.handle(input);
    }
    assert!(nav.menu_is_open());
    // The value encoders wait while the menu is open.
    assert!(!nav.handle(Input::ValueTurn(0, 1)));

    nav.handle(Input::Turn(-9));
    nav.handle(Input::Press);
    nav.handle(Input::Release);
    assert!(!nav.menu_is_open());
    assert_eq!(nav.view(), ViewId::Patches);
}

#[test]
fn holding_again_closes_the_menu_where_it_was() {
    let mut nav = Nav::new(TWO_LAYERS);
    for input in menu().into_iter().chain([Input::Turn(-2)]).chain(menu()) {
        nav.handle(input);
    }
    assert!(!nav.menu_is_open());
    assert_eq!(nav.view(), ViewId::Parameters);
}

#[test]
fn one_layer_leaves_the_layer_view_out() {
    let mut nav = Nav::new(ONE_LAYER);
    for input in menu() {
        nav.handle(input);
    }
    let mut buffers = Buffers::default();
    let frame = nav.frame(&mut buffers);
    assert_eq!(
        frame.menu.unwrap().items,
        ["Patches", "Parameters", "Mod Matrix", "Sequencer"]
    );
}

#[test]
fn pushing_and_turning_jumps_between_sections() {
    let mut nav = Nav::new(TWO_LAYERS);
    let mut jump = |detents| {
        nav.handle(Input::Press);
        nav.handle(Input::Turn(detents));
        nav.handle(Input::Hold);
        nav.handle(Input::Release);
        assert!(!nav.menu_is_open());
        nav.tab()
    };
    assert_eq!([jump(1), jump(1), jump(1)], [3, 4, 5]);
    assert_eq!(jump(-1), 4);
    assert_eq!([jump(-1), jump(-1)], [3, 0]);
    // Past the first section is the last one.
    assert_eq!(jump(-1), 19);
    assert_eq!(jump(1), 0);
}

#[test]
fn unison_stops_at_the_voices_of_one_layer() {
    for (mode_detents, voices) in [(0, 6), (1, 3), (2, 3)] {
        let mut nav = Nav::new(TWO_LAYERS);
        for input in menu()
            .into_iter()
            .chain([Input::Turn(LAYERS as i8 - 2), Input::Press, Input::Release])
            .chain([Input::ValueTurn(0, mode_detents)])
            .chain(menu())
            .chain([Input::Turn(1), Input::Press, Input::Release])
            .chain([Input::Turn(UNISON_TAB)])
        {
            nav.handle(input);
        }
        nav.handle(Input::ValueTurn(0, 100));
        let mut buffers = Buffers::default();
        let View::Parameters(page) = nav.frame(&mut buffers).view else {
            panic!("not the parameters");
        };
        let Some(Widget::Value {
            text,
            selected,
            count,
        }) = page.columns[0].map(|c| c.widget)
        else {
            panic!("not a value");
        };
        assert_eq!(count, voices + 1);
        assert_eq!((text, selected), ("Chord", voices));
        // One turn back is the most voices there are, as a plain number.
        nav.handle(Input::ValueTurn(0, -1));
        let mut buffers = Buffers::default();
        let View::Parameters(page) = nav.frame(&mut buffers).view else {
            panic!("not the parameters");
        };
        let Some(Widget::Value { text, .. }) = page.columns[0].map(|c| c.widget) else {
            panic!("not a value");
        };
        assert_eq!(text.len(), 1);
        assert_eq!(text.chars().next(), char::from_digit(voices as u32, 10));
    }
}

#[test]
fn effect_knobs_take_the_effects_names() {
    let mut nav = approved_synth();
    nav.handle(Input::Turn(FX_TAB));
    assert_eq!(column_labels(&nav), ["Type", "Mix", "Time", "Color"]);
    // Reverb is not a delay: no clock switch.
    assert_eq!(switch_labels(&nav), ["On"]);

    nav.handle(Input::ValueTurn(0, -20));
    assert_eq!(column_labels(&nav), ["Type", "Mix", "Delay", "Feedback"]);
    assert_eq!(switch_labels(&nav), ["On", "Clk Sync"]);

    nav.handle(Input::ValueTurn(0, 100));
    assert_eq!(column_labels(&nav), ["Type", "Mix", "Cutoff", "Gain"]);
}

#[test]
fn a_synced_lfo_rate_is_a_step_list() {
    let mut nav = approved_synth();
    nav.handle(Input::Turn(LFO1_TAB));
    assert_eq!(knob_text(&nav, 2), "0.37 Hz");

    nav.handle(Input::ValuePress(0));
    nav.handle(Input::ValueRelease(0));
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("not the parameters");
    };
    let Some(Widget::List { options, selected }) = page.columns[2].map(|c| c.widget) else {
        panic!("not a list");
    };
    assert_eq!(options[selected], "1 Step");
}

/// The synth of the approved screens: their values, tracks and notes.
fn approved_synth() -> Nav {
    const DUMMY: [(ParamId, f32); 38] = [
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync), 0.0),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset), 0.0),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch), 24.0),
        // The knob reaches 99, so this shows 50 % half way up.
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.4951),
        (ParamId::hesper(HesperParam::SubLevel), 0.25),
        (ParamId::hesper(HesperParam::Mix), 0.5),
        (ParamId::hesper(HesperParam::Slop), 0.1),
        (ParamId::Voice(VoiceParam::UnisonMode), 3.0),
        (ParamId::Voice(VoiceParam::UnisonDetune), 4.8),
        (ParamId::Voice(VoiceParam::KeyMode), 2.0),
        (ParamId::Voice(VoiceParam::GlideEnabled), 1.0),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide), 0.55),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide), 0.55),
        (ParamId::Filter(FilterParam::Cutoff), 1100.0),
        (ParamId::Filter(FilterParam::Resonance), 0.3),
        (ParamId::Filter(FilterParam::Poles), 1.0),
        (ParamId::Env(EnvId::Filter, EnvParam::Amount), 0.4),
        (ParamId::Env(EnvId::Amp, EnvParam::Velocity), 0.5),
        (ParamId::Env(EnvId::Amp, EnvParam::Amount), 1.0),
        (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.1),
        (ParamId::Env(EnvId::Amp, EnvParam::Decay), 1.2),
        (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.8),
        (ParamId::Env(EnvId::Amp, EnvParam::Release), 0.9),
        (ParamId::Layer(LayerParam::ProgramVolume), 0.8),
        (ParamId::AuxEnv(AuxEnvParam::Destination), 10.0),
        (ParamId::Env(EnvId::Aux, EnvParam::Amount), 0.4),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination), 10.0),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.3),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 0.37),
        (ParamId::Effect(EffectParam::Enabled), 1.0),
        (ParamId::Effect(EffectParam::Type), 9.0),
        (ParamId::Effect(EffectParam::Mix), 0.35),
        (ParamId::Effect(EffectParam::Param1), 0.6),
        (ParamId::Effect(EffectParam::Param2), 0.45),
        (ParamId::Layer(LayerParam::Bpm), 120.0),
        (ParamId::Layer(LayerParam::ClockDivide), 6.0),
        (ParamId::Voice(VoiceParam::PitchBendRange), 2.04),
    ];
    let mut layer = LayerPatch::default();
    for (id, value) in DUMMY {
        layer.set_param(id, value);
    }

    let mut nav = Nav::new(TWO_LAYERS);
    nav.sync(&snapshot(layer));
    nav.ui_mut()
        .sequencer
        .sync(&pattern_copy(&gated_pattern(), 0));
    nav.set_loaded(Loaded {
        count: 1,
        program: Some((0, 0)),
        edited: false,
    });
    // The sequencer screens look at the fifth step.
    nav.ui_mut().sequencer.position = 4;
    nav
}

/// `pattern` as number `selected`, from 0, of two.
fn pattern_copy(pattern: &Pattern, selected: u8) -> PatternCopy {
    let bank = PatternBank::from_patterns([pattern.clone(), pattern.clone()], selected);
    let mut copy = PatternCopy::new();
    copy.copy(Some(&bank));
    copy
}

/// The lanes of the sequencer screen.
fn gated_pattern() -> Pattern {
    // 127 is a step that is off.
    const LANES: [(ModDestination, &[u8]); 3] = [
        (
            ModDestination::FilterCutoff,
            &[
                40, 70, 30, 55, 100, 127, 80, 20, 60, 90, 35, 75, 95, 50, 65, 25,
            ],
        ),
        (
            ModDestination::Osc1Frequency,
            &[
                24, 24, 48, 24, 36, 24, 60, 24, 24, 48, 24, 36, 72, 24, 48, 36,
            ],
        ),
        (
            ModDestination::FilterResonance,
            &[90, 40, 70, 40, 90, 40, 70, 40],
        ),
    ];
    let mut pattern = Pattern::default();
    let gate = RowSettings {
        kind: RowKind::Gate,
        ..RowSettings::default()
    };
    insert(&mut pattern, gate);
    for (step, value) in pattern.rows[0].note_steps_mut().iter_mut().enumerate() {
        value.on = step != 5 && step != 11;
    }
    for (destination, steps) in LANES {
        let row = insert(
            &mut pattern,
            RowSettings {
                step_count: steps.len() as u8,
                ..RowSettings::for_param(ParamSettings {
                    target: ParamTarget::Destination(destination.into()),
                    ..ParamSettings::default()
                })
            },
        );
        for (step, &value) in pattern.rows[row].param_steps_mut().iter_mut().zip(steps) {
            step.on = value != 127;
            step.value = Percent::from_percent(value.into());
        }
    }
    pattern
}

/// The notes of the sequencer screen.
fn note_pattern() -> Pattern {
    const NOTES: [&[u8]; 12] = [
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
    ];
    let mut pattern = Pattern::default();
    for lane in 0..2 {
        let settings = RowSettings {
            step_count: 12,
            ..RowSettings::for_note(60)
        };
        let row = insert(&mut pattern, settings);
        for (step, notes) in pattern.rows[row].note_steps_mut().iter_mut().zip(NOTES) {
            if let Some(&note) = notes.get(lane) {
                step.on = true;
                step.pitch = note as i8 - 60;
            }
        }
    }
    pattern
}

/// Adds a row after the others, and returns its number.
fn insert(pattern: &mut Pattern, settings: RowSettings) -> usize {
    let row = pattern.rows.len();
    pattern.apply(PatternEdit::InsertRow {
        row: row as u8,
        settings,
    });
    row
}

/// A Micro 6 on the mod matrix, playing `layer`.
fn on_the_matrix(layer: LayerPatch) -> Nav {
    let mut nav = Nav::new(TWO_LAYERS);
    nav.sync(&snapshot(layer));
    open(&mut nav, MOD_MATRIX);
    nav
}

/// The list's first row, its cursor, and the rows in view as they read.
fn routes(nav: &Nav) -> (usize, usize, std::vec::Vec<std::string::String>) {
    let mut buffers = Buffers::default();
    let View::Own(Screen::Modulation(list)) = nav.frame(&mut buffers).view else {
        panic!("not the mod matrix");
    };
    let rows = list
        .rows
        .iter()
        .map(|row| {
            let state = if row.enabled { "on" } else { "off" };
            std::format!("{} > {} {} {state}", row.source, row.destination, row.text)
        })
        .collect();
    (list.top, list.cursor, rows)
}

fn push(nav: &mut Nav, column: usize) {
    nav.handle(Input::ValuePress(column));
    nav.handle(Input::ValueRelease(column));
}

fn snapshot(layer: LayerPatch) -> Snapshot {
    Snapshot {
        layer,
        pattern: PatternCopy::new(),
        mode: LayerMode::Normal,
        split_point: 60,
        edit_layer: LayerId::A,
    }
}

/// Answers for the program store, with the names of the approved screens.
fn give_names(nav: &mut Nav) {
    const NAMES: [&str; 12] = [
        "LosVangelis2041",
        "Warm Pad",
        "Brass Stab",
        "Sync Lead",
        "Soft Keys",
        "Sub Bass",
        "Glass Bells",
        "Slow Strings",
        "Init Patch",
        "Wobble",
        "Pluck",
        "Night Choir",
    ];
    while let Some((bank, program)) = nav.missing_name() {
        let index = usize::from(bank) * 5 + usize::from(program);
        let mut name = PatchName::new();
        name.push_str(NAMES[index % NAMES.len()]).unwrap();
        nav.set_name(bank, program, &name);
    }
}

fn actions(nav: &mut Nav) -> std::vec::Vec<Action> {
    core::iter::from_fn(|| nav.next_action()).collect()
}

/// Picks a view from the menu.
fn open(nav: &mut Nav, view: usize) {
    for input in menu().into_iter().chain([
        Input::Turn(-5),
        Input::Turn(view as i8),
        Input::Press,
        Input::Release,
    ]) {
        nav.handle(input);
    }
}

fn menu() -> std::vec::Vec<Input> {
    std::vec![Input::Press, Input::Hold, Input::Release]
}

fn knob_text(nav: &Nav, column: usize) -> std::string::String {
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("not the parameters");
    };
    let Some(Widget::Knob { text, .. }) = page.columns[column].map(|c| c.widget) else {
        panic!("not a knob");
    };
    text.into()
}

fn switch_is_on(nav: &Nav, column: usize) -> bool {
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("not the parameters");
    };
    page.toggles[column].unwrap().on
}

fn column_labels(nav: &Nav) -> std::vec::Vec<std::string::String> {
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("not the parameters");
    };
    page.columns
        .iter()
        .flatten()
        .map(|c| c.label.into())
        .collect()
}

fn switch_labels(nav: &Nav) -> std::vec::Vec<std::string::String> {
    let mut buffers = Buffers::default();
    let View::Parameters(page) = nav.frame(&mut buffers).view else {
        panic!("not the parameters");
    };
    page.toggles
        .iter()
        .flatten()
        .map(|t| t.label.into())
        .collect()
}

#[test]
fn shift_and_a_control_click_edit_the_other_layer() {
    let mut nav = Nav::new(Instrument {
        voices: 16,
        layers: 2,
    });
    let click = |nav: &mut Nav| {
        nav.handle(Input::Press);
        nav.handle(Input::Release);
        nav.next_action()
    };
    let edits = |action: Option<Action>| match action {
        Some(Action::Control(ControlMessage::SetEditLayer(layer))) => LayerId::try_from(layer).ok(),
        _ => None,
    };

    nav.handle(Input::Shift(true));
    assert_eq!(edits(click(&mut nav)), Some(LayerId::B));
    assert_eq!(edits(click(&mut nav)), Some(LayerId::A));
    nav.handle(Input::Shift(false));
    assert!(click(&mut nav).is_none());

    // Without a shift key: the control held, and the first value encoder.
    nav.handle(Input::Press);
    nav.handle(Input::ValueTurn(0, 1));
    assert_eq!(edits(nav.next_action()), Some(LayerId::B));
    nav.handle(Input::Release);
    assert!(nav.next_action().is_none());
}

#[test]
fn shift_or_a_held_control_and_a_value_push_jump_to_a_view() {
    let mut nav = Nav::new(Instrument {
        voices: 16,
        layers: 2,
    });
    let push = |nav: &mut Nav, column| {
        nav.handle(Input::ValuePress(column));
        nav.handle(Input::ValueRelease(column));
    };

    nav.handle(Input::Shift(true));
    for (column, view) in [
        (0, ViewId::Patches),
        (2, ViewId::Modulation),
        (3, ViewId::Sequencer),
        (1, ViewId::Parameters),
    ] {
        push(&mut nav, column);
        assert_eq!(nav.view(), view);
    }
    nav.handle(Input::Shift(false));

    // Held long enough for the menu, which the jump closes.
    nav.handle(Input::Press);
    nav.handle(Input::Hold);
    push(&mut nav, 3);
    nav.handle(Input::Release);
    assert_eq!(nav.view(), ViewId::Sequencer);
    assert!(!nav.menu_is_open());
    assert!(nav.next_action().is_none());
}
