//! How Chimera plays the patches of the desktop host's deck.

use synth_chimera::MAX_TIMBRES;
use synth_chimera::{Multi, ParamId};
use synth_desktop_core::patches::{PatchPlayer, deck};

use crate::{output::Control, patch_format::ChimeraPatches};

const PREVIEW_NOTE: u8 = 48;
const PREVIEW_VELOCITY: f32 = 0.8;

/// The live patch with its library, history and browser.
pub type PatchDeck = deck::PatchDeck<ChimeraPatches, ()>;

pub struct ChimeraPlayer<'a> {
    control: &'a Control,
    /// Whether the arpeggiator holds the notes of what plays now.
    holds: u8,
    muted: bool,
}

impl<'a> ChimeraPlayer<'a> {
    /// `multi` is what plays now.
    pub fn new(control: &'a Control, multi: &Multi, muted: bool) -> Self {
        Self {
            control,
            holds: holding_layers(multi),
            muted,
        }
    }
}

/// The layers whose arpeggiator holds its notes, one bit each.
fn holding_layers(multi: &Multi) -> u8 {
    let layers = multi.layers().iter().enumerate();
    layers
        .filter(|(_, layer)| layer.program.arp.enabled && layer.program.arp.hold)
        .fold(0, |bits, (index, _)| bits | 1 << index)
}

impl PatchPlayer<Multi> for ChimeraPlayer<'_> {
    type View = ();

    fn view(&self) {}

    fn play(&mut self, multi: &Multi) {
        self.holds = holding_layers(multi);
        self.control.engine.play_multi(multi);
        self.control.engine.set_edit_layer(self.control.edit);
    }

    fn send(&mut self, multi: &Multi) {
        self.control.send_patch(&multi.layer(0).program);
    }

    /// A pattern plays on through this, if the layers are as many and there are few
    /// changes to their patterns.
    fn restore(&mut self, from: &Multi, to: &Multi) {
        let engine = &self.control.engine;
        if from.count() != to.count() {
            self.play(to);
        } else {
            self.holds = holding_layers(to);
            for (index, (old, new)) in from.layers().iter().zip(to.layers()).enumerate() {
                if old.zone != new.zone {
                    engine.set_zone(index, new.zone);
                }
                let (old, new) = (&old.program, &new.program);
                if !engine.change_patterns(index, &old.patterns, &new.patterns) {
                    engine.play_program(index, new);
                } else if old.patch != new.patch {
                    engine.play_patch(index, new);
                }
            }
        }
        if from.layer(0).program.patch != to.layer(0).program.patch {
            self.send(to);
        }
    }

    fn revert(&mut self, multi: &Multi, (): ()) {
        self.play(multi);
        self.send(multi);
    }

    /// On the engine alone: the hardware does not have the patch yet.
    fn preview_note(&mut self, on: bool) {
        let engine = &self.control.engine;
        if on {
            engine.note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
            return;
        }
        // An arpeggio on Hold would play the note on and on.
        let holding = (0..MAX_TIMBRES).filter(|layer| self.holds & 1 << layer != 0);
        for layer in holding.clone() {
            engine.set_param(layer, ParamId::ArpHold, 0.0);
        }
        engine.note_off(PREVIEW_NOTE);
        for layer in holding {
            engine.set_param(layer, ParamId::ArpHold, 1.0);
        }
    }

    fn muted(&self) -> bool {
        self.muted
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use tempfile::TempDir;

    use synth_chimera::{Multi, ParamId, Program};
    use synth_desktop_core::{
        config::Entries,
        library::ui::BrowserSettings,
        patches::{PatchPlayer, bar::patch_bar},
    };

    use crate::{
        patch_format::History,
        patch_player::{ChimeraPlayer, PatchDeck},
        patch_store,
        test_engine::{Played, with_note},
    };

    #[test]
    fn the_preview_of_a_held_arpeggio_ends() {
        let mut played = Played::new();
        let control = played.control();
        let mut held = Program::default();
        held.arp.enabled = true;
        held.arp.hold = true;

        // The hold is that of the patch played last, not of the one before.
        let mut player = ChimeraPlayer::new(&control, &Multi::default(), false);
        player.play(&held.clone().into());
        player.preview_note(true);
        played.play();
        assert!(played.engine.is_sounding());
        player.preview_note(false);
        played.play();
        assert!(!played.engine.is_sounding());
        assert_eq!(played.engine.patch(), &held.patch);
    }

    #[test]
    fn browsing_plays_each_patch_and_can_go_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        deck.patch.set_param(0, ParamId::ArpEnabled, 1.0);
        let before = deck.patch.clone();

        let mut played = Played::new();
        let control = played.control();
        let mut player = ChimeraPlayer::new(&control, &deck.patch, true);
        deck.toggle_browser(&mut player);
        deck.step(&mut player, -1);
        let saved = deck.store.load_patch(deck.store.loaded_name()).unwrap();
        assert_ne!(saved, before);
        assert_eq!(deck.patch, saved);
        played.play();
        assert_eq!(played.engine.patch(), &saved.layer(0).program.patch);

        // Esc, as the browser hears it.
        let ctx = egui::Context::default();
        let mut input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        deck.take_keys(&ctx, &mut input, false);
        let _ = ctx.run_ui(input, |ui| {
            patch_bar(ui, &mut deck, &mut player, Multi::default, |_, _, _| None);
        });
        assert!(!deck.is_browsing());
        assert_eq!(deck.patch, before);
        assert_eq!(deck.store.loaded_path(), None);
        played.play();
        assert_eq!(played.engine.patch(), &before.layer(0).program.patch);
    }

    #[test]
    fn undo_and_redo_reach_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        deck.record();
        let before = deck.patch.clone();
        deck.patch.set_param(0, ParamId::ResonatorDamping, 0.9);
        let after = deck.patch.clone();

        let mut played = Played::new();
        let control = played.control();
        let mut player = ChimeraPlayer::new(&control, &deck.patch, false);
        deck.undo(&mut player);
        played.play();
        assert_eq!(
            (&deck.patch, played.engine.patch()),
            (&before, &before.layer(0).program.patch)
        );
        deck.redo(&mut player);
        played.play();
        assert_eq!(
            (&deck.patch, played.engine.patch()),
            (&after, &after.layer(0).program.patch)
        );
    }

    /// A program that is played again starts its pattern again.
    #[test]
    fn a_pattern_plays_on_through_undo() {
        let mut played = Played::new();
        let control = played.control();
        let before = with_note(48, 0);
        let mut after = with_note(48, 3);
        after.set_param(ParamId::ResonatorDamping, 0.9);
        control.play_multi(&before.clone().into());
        control.engine.run_sequencer(0, true);
        played.take();
        played.engine.process_interleaved(&mut [0.0; 9_000], 1);
        let mut player = ChimeraPlayer::new(&control, &Multi::default(), false);
        player.restore(&before.clone().into(), &after.clone().into());
        played.take();
        assert_eq!(played.engine.pattern_position().unwrap().steps[0], Some(1));
        assert_eq!(played.engine.patterns(), Some(&after.patterns));
        assert_eq!(played.engine.patch(), &after.patch);
    }

    fn deck(dir: &TempDir) -> PatchDeck {
        PatchDeck::new(
            patch_store::open(dir.path(), &Entries::new()),
            History::load(dir.path()),
            BrowserSettings::default(),
            Multi::default(),
        )
    }
}
