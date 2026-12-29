//! How Talos plays the programs of the desktop host's deck.

use noctum_desktop_core::patches::{PatchPlayer, deck};
use noctum_talos::Program;

use crate::{output::Control, patch_format::TalosPatches};

const PREVIEW_VOICE: usize = 0;
const PREVIEW_VELOCITY: f32 = 0.8;

/// The live program with its library, history and browser.
pub type PatchDeck = deck::PatchDeck<TalosPatches, ()>;

pub struct TalosPlayer<'a> {
    pub control: &'a Control,
    pub muted: bool,
}

impl PatchPlayer<Program> for TalosPlayer<'_> {
    type View = ();

    fn view(&self) {}

    fn play(&mut self, program: &Program) {
        self.control.engine.play_program(program);
    }

    fn send(&mut self, program: &Program) {
        self.control.send_kit(&program.kit);
    }

    /// A pattern plays on through this, if there are few changes to the patterns.
    fn restore(&mut self, from: &Program, to: &Program) {
        let engine = &self.control.engine;
        if !engine.change_patterns(&from.patterns, &to.patterns) {
            engine.play_program(to);
        } else if from.kit != to.kit {
            engine.play_kit(&to.kit);
        }
        if from.kit != to.kit {
            self.send(to);
        }
    }

    fn revert(&mut self, program: &Program, (): ()) {
        self.play(program);
        self.send(program);
    }

    /// On the engine alone: the hardware does not have the kit yet.
    fn preview_note(&mut self, on: bool) {
        let velocity = on.then_some(PREVIEW_VELOCITY);
        self.control.engine.pad(PREVIEW_VOICE, velocity);
    }

    fn muted(&self) -> bool {
        self.muted
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use noctum_desktop_core::{library::ui::BrowserSettings, patches::PatchPlayer};
    use noctum_talos::Program;

    use crate::{
        patch_format::History,
        patch_player::{PatchDeck, TalosPlayer},
        patch_store,
        test_engine::{Played, with_hit},
    };

    #[test]
    fn stepping_through_the_kits_plays_each() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        let mut played = Played::new();
        let control = played.control();
        let mut player = TalosPlayer {
            control: &control,
            muted: true,
        };
        deck.step(&mut player, 1);
        let loaded = deck.store.load_patch(deck.store.loaded_name()).unwrap();
        assert_eq!(deck.patch, loaded);
        played.take();
        assert_eq!(played.engine.kit(), &loaded.kit);
        assert_eq!(played.engine.patterns(), Some(&loaded.patterns));
    }

    #[test]
    fn undo_and_redo_reach_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        deck.record();
        let before = deck.patch.kit;
        deck.patch.kit.drive = 0.9;
        let after = deck.patch.kit;

        let mut played = Played::new();
        let control = played.control();
        let mut player = TalosPlayer {
            control: &control,
            muted: false,
        };
        deck.undo(&mut player);
        played.take();
        assert_eq!((&deck.patch.kit, played.engine.kit()), (&before, &before));
        deck.redo(&mut player);
        played.take();
        assert_eq!((&deck.patch.kit, played.engine.kit()), (&after, &after));
    }

    /// A program that is played again starts its pattern again.
    #[test]
    fn a_pattern_plays_on_through_undo() {
        let mut played = Played::new();
        let control = played.control();
        let before = with_hit(0, 0);
        let mut after = with_hit(0, 3);
        after.kit.drive = 0.9;
        control.play_program(&before);
        control.engine.run_sequencer(true);
        played.take();
        played.engine.process_interleaved(&mut [0.0; 9_000], 1);
        let mut player = TalosPlayer {
            control: &control,
            muted: false,
        };
        player.restore(&before, &after);
        played.take();
        assert_eq!(played.engine.pattern_position().unwrap().steps[0], Some(1));
        assert_eq!(played.engine.patterns(), Some(&after.patterns));
        assert_eq!(played.engine.kit(), &after.kit);
    }

    fn deck(dir: &TempDir) -> PatchDeck {
        PatchDeck::new(
            patch_store::open(dir.path()),
            History::load(dir.path()),
            BrowserSettings::default(),
            Program::default(),
        )
    }
}
