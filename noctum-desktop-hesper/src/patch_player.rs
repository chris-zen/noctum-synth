//! How Hesper plays the patches of the desktop host's deck: on its engine and
//! MIDI output, with the layer on screen.

use noctum_core::sequencer::BankEdit;
use noctum_desktop_core::patches::{PatchPlayer, deck};
use noctum_hesper::instrument::{
    ControlMessage, GlobalParam, LayerId, LayerMode, LayerPatch, LayerTarget, ModMatrixSlot,
    PatchFile, Program, midi::ProgramTarget,
};

use crate::{
    engine::{MAX_PATTERN_EDITS, MidiProgram, SynthEngineControl},
    patch_format::HesperPatches,
};

const PREVIEW_NOTE: u8 = 60;
const PREVIEW_VELOCITY: f32 = 0.8;

/// The live program with its library, history and browser. Going back from
/// browsing also goes back to the layer that was on screen.
pub type PatchDeck = deck::PatchDeck<HesperPatches, LayerId>;

pub(crate) struct HesperPlayer<'a> {
    pub engine: &'a SynthEngineControl,
    /// The layer on screen: A after a load.
    pub edit_layer: &'a mut LayerId,
    pub muted: bool,
}

impl PatchPlayer<Program> for HesperPlayer<'_> {
    type View = LayerId;

    fn view(&self) -> LayerId {
        *self.edit_layer
    }

    fn play(&mut self, patch: &Program) {
        *self.edit_layer = LayerId::A;
        self.engine.load_program_unsent(patch);
        if self.muted {
            self.engine.mute_all_layers();
        }
    }

    fn send(&mut self, patch: &Program) {
        let _ = self.engine.send_midi_program(patch);
    }

    /// A running pattern plays on through this, unless the layers are set up
    /// anew or the patterns change too much.
    fn restore(&mut self, from: &Program, to: &Program) {
        match changes(from, to) {
            Some(Changes {
                sound: None,
                patterns,
            }) => {
                for (layer, edit) in patterns {
                    self.engine.edit_pattern(layer, edit);
                }
            }
            Some(Changes {
                sound: Some(mut messages),
                patterns,
            }) => {
                messages.extend(patterns.into_iter().map(|(layer, edit)| {
                    ControlMessage::EditPattern {
                        target: LayerTarget::Explicit(layer.into()),
                        edit,
                    }
                }));
                self.engine
                    .change_program_in_place(messages, to, *self.edit_layer, self.muted);
            }
            None => self
                .engine
                .reload_program_preserving_edit(to, *self.edit_layer, self.muted),
        }
    }

    fn revert(&mut self, patch: &Program, edit_layer: LayerId) {
        *self.edit_layer = edit_layer;
        self.engine
            .reload_program_preserving_edit(patch, edit_layer, self.muted);
    }

    fn preview_note(&mut self, on: bool) {
        if on {
            self.engine.preview_note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
        } else {
            self.engine.preview_note_off(PREVIEW_NOTE);
        }
    }

    fn muted(&self) -> bool {
        self.muted
    }
}

/// Shows what a MIDI Program Change loaded, a whole program or one layer of it;
/// the engine plays it already.
pub(crate) fn show_midi_program(
    deck: &mut PatchDeck,
    player: &mut HesperPlayer<'_>,
    loaded: MidiProgram,
) {
    let MidiProgram {
        target,
        path,
        program,
    } = loaded;
    deck.show_playing(player, |player, patch, store| match target {
        ProgramTarget::Whole => {
            *patch = program;
            *player.edit_layer = LayerId::A;
            if store.existing(&path).is_none() {
                store.refresh();
            }
            store.set_loaded_patch(path.as_str(), patch);
        }
        ProgramTarget::Layer(layer) => {
            let before = patch.clone();
            *patch.layer_mut(layer) = program.patch.layer_a;
            *patch.patterns.layer_mut(layer) = program.patterns.layer_a;
            store.set_mixed(before);
        }
    });
}

/// What leads from one program to another while it plays.
#[derive(Debug, PartialEq)]
struct Changes {
    /// The messages for all but the patterns, `None` if nothing else differs.
    sound: Option<Vec<ControlMessage>>,
    patterns: Vec<(LayerId, BankEdit)>,
}

/// The changes from one program to another, for a running pattern to play on
/// through. `None` if only loading the program will do, which starts it again:
///
/// * the layer mode differs, or the split point while split: the engine sets its
///   layers up anew for these, which stops their patterns;
/// * the patterns differ by more than [`MAX_PATTERN_EDITS`] edits.
fn changes(from: &Program, to: &Program) -> Option<Changes> {
    if from.patch.mode != to.patch.mode
        || (to.patch.mode == LayerMode::Split && from.patch.split_point != to.patch.split_point)
    {
        return None;
    }

    let mut patterns = Vec::new();
    for layer in [LayerId::A, LayerId::B] {
        from.patterns
            .layer(layer)
            .edits_to(to.patterns.layer(layer), |edit| {
                patterns.push((layer, edit))
            });
    }
    if patterns.len() > MAX_PATTERN_EDITS {
        return None;
    }

    let json = |patch: &Program| serde_json::to_string(&PatchFile::from(patch)).ok();
    let mut reached = from.clone();
    reached.patterns.clone_from(&to.patterns);
    if json(&reached)? == json(to)? {
        return Some(Changes {
            sound: None,
            patterns,
        });
    }

    let mut messages = Vec::new();
    if from.patch.split_point != to.patch.split_point {
        reached.patch.split_point = to.patch.split_point;
        messages.push(GlobalParam::SplitPoint(to.patch.split_point).into());
    }
    for layer in [LayerId::A, LayerId::B] {
        layer_changes(
            layer,
            reached.patch.layer_mut(layer),
            to.patch.layer(layer),
            &mut messages,
        );
    }
    // Should a layer hold anything that no message carries, load the program.
    (json(&reached)? == json(to)?).then_some(Changes {
        sound: Some(messages),
        patterns,
    })
}

/// Adds the messages that bring the layer from `reached` to `to`, and makes
/// their changes in `reached`. The name takes no message.
fn layer_changes(
    layer: LayerId,
    reached: &mut LayerPatch,
    to: &LayerPatch,
    messages: &mut Vec<ControlMessage>,
) {
    let target = LayerTarget::Explicit(layer.into());

    let mut params = Vec::new();
    reached.for_each_param(|param, value| params.push((param, value)));
    let mut current = params.into_iter();
    to.for_each_param(|param, value| {
        if current.next() != Some((param, value)) {
            reached.set_param(param, value);
            messages.push(ControlMessage::SetParam {
                target,
                param: param.into(),
                value,
            });
        }
    });

    let fields = |slot: ModMatrixSlot| (slot.enabled, slot.source, slot.destination, slot.amount);
    let mut routes = Vec::new();
    reached.for_each_modulation(|_, slot| routes.push(fields(slot)));
    let mut current = routes.into_iter();
    to.for_each_modulation(|route, slot| {
        if current.next() != Some(fields(slot)) {
            reached.set_modulation(
                route,
                slot.enabled,
                slot.source,
                slot.destination,
                slot.amount,
            );
            messages.push(ControlMessage::SetModulation {
                target,
                slot: route.slot(),
                route: slot.into(),
            });
        }
    });

    if reached.unison_chord != to.unison_chord {
        reached.unison_chord = to.unison_chord;
        messages.push(ControlMessage::SetUnisonChord {
            target,
            chord: to.unison_chord,
        });
    }
    reached.name.clone_from(&to.name);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eframe::egui;
    use tempfile::TempDir;

    use noctum_core::sequencer::{BankEdit, PatternEdit, RowSettings};
    use noctum_desktop_core::library::{LibraryPath, ui::BrowserSettings};
    use noctum_hesper::instrument::{
        ChordMemory, LayerId, LayerMode, ModDestination, ModRoute, ModSource, ParamId, Patch,
        Program, midi::ProgramTarget,
    };

    use crate::{
        engine::{MidiProgram, SynthEngineBridge, create_synth_engine_bridge},
        patch_format::History,
        patch_player::{Changes, HesperPlayer, PatchDeck, changes, show_midi_program},
        patch_store,
    };

    const MINE: &str = "Mine/Bass";
    const FACTORY: &str = "Factory/Prophet-Rev2/Bank 1/F1-001-Pad";

    #[test]
    fn a_whole_program_by_midi_is_the_loaded_patch() {
        let mut app = Fixture::new();
        app.edit_layer = LayerId::B;
        app.show(ProgramTarget::Whole);

        assert_eq!(app.deck.store.loaded_name(), FACTORY);
        assert_eq!(app.edit_layer, LayerId::A);
        assert_eq!(app.deck.patch.mode, LayerMode::Split);
        assert!(!app.deck.store.is_modified(&app.deck.patch));
    }

    #[test]
    fn a_layer_by_midi_leaves_the_rest_and_save_asks_for_a_name() {
        let mut app = Fixture::new();
        app.edit_layer = LayerId::B;
        app.deck.patch.layer_a.filter.cutoff = 321.0;
        let before = app.deck.patch.clone();
        app.show(ProgramTarget::Layer(LayerId::B));

        assert_eq!(app.deck.patch.layer_b.filter.resonance, 0.9);
        assert!(app.deck.patch.patterns.layer_b.has_rows());
        assert_eq!(app.deck.patch.layer_a.filter.cutoff, 321.0);
        assert_eq!(app.deck.patch.patterns.layer_a, before.patterns.layer_a);
        assert_eq!(app.deck.patch.mode, before.mode);
        assert_eq!(app.edit_layer, LayerId::B);

        assert!(app.deck.store.is_modified(&app.deck.patch));
        assert_eq!(app.deck.store.save_in_place(), None);

        // Also after a restart.
        app.deck.persist();
        let mut again = patch_store::open_at(app.root.path());
        let (patch, name, baseline) = again.load_autosave().unwrap();
        again.restore_autosave_metadata(&name, baseline);
        assert!(again.is_modified(&patch));
        assert_eq!(again.save_in_place(), None);
    }

    #[test]
    fn one_undo_brings_back_the_edits_that_a_program_change_replaced() {
        let targets = [ProgramTarget::Whole, ProgramTarget::Layer(LayerId::A)];
        for target in targets {
            let mut app = Fixture::new();
            app.deck.patch.layer_a.filter.cutoff = 321.0;
            // Several changes in a row count as one, like browsing.
            app.show(target);
            app.show(ProgramTarget::Layer(LayerId::B));
            app.undo();
            assert_eq!(app.deck.patch.layer_a.filter.cutoff, 321.0);
            assert_eq!(app.deck.patch.mode, LayerMode::Normal);
            assert_eq!(app.deck.store.loaded_name(), MINE);
            assert!(app.deck.store.is_modified(&app.deck.patch));
        }
    }

    #[test]
    fn one_undo_brings_back_an_edit_of_the_same_program() {
        let mut app = Fixture::new();
        app.show(ProgramTarget::Whole);
        app.deck.history.settle();
        app.deck.record();
        app.deck.patch.layer_a.filter.cutoff = 321.0;
        app.deck.record();
        app.show(ProgramTarget::Whole);
        assert_ne!(app.deck.patch.layer_a.filter.cutoff, 321.0);
        app.undo();
        assert_eq!(app.deck.patch.layer_a.filter.cutoff, 321.0);
    }

    #[test]
    fn a_patch_waiting_to_be_sent_is_not_sent_after_a_program_change() {
        let mut app = Fixture::new();
        // A patch stepped to is sent only once rested on.
        app.with_player(|deck, player| deck.step(player, 1));
        app.show(ProgramTarget::Whole);
        std::thread::sleep(Duration::from_millis(300));
        app.with_player(|deck, player| deck.tick(&egui::Context::default(), player));
        assert!(app.bridge.control.midi_output().cached_program().is_none());
    }

    #[test]
    fn a_change_of_sound_or_patterns_is_made_while_playing() {
        let before = Program::default();
        let mut after = before.clone();
        let insert = BankEdit::Pattern {
            pattern: 0,
            edit: PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            },
        };
        after.patterns.layer_b.apply(insert);
        assert_eq!(
            changes(&before, &after),
            Some(Changes {
                sound: None,
                patterns: vec![(LayerId::B, insert)],
            })
        );

        after.layer_a.filter.cutoff = 300.0;
        let found = changes(&before, &after).unwrap();
        assert_eq!(found.sound.map(|messages| messages.len()), Some(1));
        assert_eq!(found.patterns, [(LayerId::B, insert)]);

        after.patch.mode = LayerMode::Stack;
        assert_eq!(changes(&before, &after), None);
    }

    /// Every field that a layer holds has a message.
    #[test]
    fn layers_that_differ_throughout_change_while_playing() {
        let mut before = Program::default();
        let mut after = Program::default();
        for id in ParamId::ALL {
            before.layer_a.set_param(id, id.spec().min);
            after.layer_a.set_param(id, id.spec().max);
            after.layer_b.set_param(id, id.spec().min);
        }
        after.layer_b.set_modulation(
            ModRoute::Free(0),
            true,
            ModSource::Lfo1,
            ModDestination::FilterCutoff,
            0.5,
        );
        after.layer_b.unison_chord = ChordMemory::from_notes([60, 64, 67]);
        after.layer_b.name.push_str("Other").unwrap();
        assert!(changes(&before, &after).is_some());
        assert!(changes(&after, &before).is_some());
    }

    /// The parts of the app that hold the live program, with the patch
    /// [`MINE`] loaded.
    struct Fixture {
        root: TempDir,
        bridge: SynthEngineBridge,
        edit_layer: LayerId,
        deck: PatchDeck,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let mut store = patch_store::open_at(root.path());
            let patch = Program::default();
            let mine = LibraryPath::parse(MINE).unwrap();
            store.save(&mine, &patch).unwrap();
            let factory = LibraryPath::parse(FACTORY).unwrap();
            store.import(&factory, &stored()).unwrap();
            let mut app = Self {
                root,
                bridge: create_synth_engine_bridge(1).1,
                edit_layer: LayerId::A,
                deck: PatchDeck::new(store, History::default(), BrowserSettings::default(), patch),
            };
            app.deck.record();
            app
        }

        fn show(&mut self, target: ProgramTarget) {
            let loaded = MidiProgram {
                target,
                path: LibraryPath::parse(FACTORY).unwrap(),
                program: stored(),
            };
            self.with_player(|deck, player| show_midi_program(deck, player, loaded));
            // What the app does once per frame.
            self.deck.record();
        }

        fn undo(&mut self) {
            self.with_player(|deck, player| deck.undo(player));
        }

        fn with_player(&mut self, act: impl FnOnce(&mut PatchDeck, &mut HesperPlayer<'_>)) {
            act(
                &mut self.deck,
                &mut HesperPlayer {
                    engine: &self.bridge.control,
                    edit_layer: &mut self.edit_layer,
                    muted: false,
                },
            );
        }
    }

    fn stored() -> Program {
        let mut program = Program::from(Patch {
            mode: LayerMode::Split,
            ..Patch::default()
        });
        program.layer_a.filter.resonance = 0.9;
        let pattern = program.patterns.layer_a.selected_mut();
        pattern.apply(PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::default(),
        });
        program
    }
}
