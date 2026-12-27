//! How Chimera plays the patches of the desktop host's deck.

use synth_chimera::{ParamId, Patch, Program};
use synth_desktop_core::patches::{PatchPlayer, deck};

use crate::{output::Control, patch_format::ChimeraPatches};

const PREVIEW_NOTE: u8 = 48;
const PREVIEW_VELOCITY: f32 = 0.8;

/// The live patch with its library, history and browser.
pub type PatchDeck = deck::PatchDeck<ChimeraPatches, ()>;

pub struct ChimeraPlayer<'a> {
    control: &'a Control,
    /// Whether the arpeggiator holds the notes of what plays now.
    holds: bool,
    muted: bool,
}

impl<'a> ChimeraPlayer<'a> {
    /// `patch` is the one that plays now.
    pub fn new(control: &'a Control, patch: &Patch, muted: bool) -> Self {
        Self {
            control,
            holds: holds_notes(patch),
            muted,
        }
    }
}

fn holds_notes(patch: &Patch) -> bool {
    patch.arp.enabled && patch.arp.hold
}

impl PatchPlayer<Program> for ChimeraPlayer<'_> {
    type View = ();

    fn view(&self) {}

    fn play(&mut self, program: &Program) {
        self.holds = holds_notes(program);
        self.control.engine.play_program(program);
    }

    fn send(&mut self, program: &Program) {
        self.control.send_patch(program);
    }

    /// A pattern plays on through this, if there are few changes to it.
    fn restore(&mut self, from: &Program, to: &Program) {
        let engine = &self.control.engine;
        if !engine.change_patterns(&from.patterns, &to.patterns) {
            self.play(to);
        } else if from.patch != to.patch {
            self.holds = holds_notes(to);
            engine.play_patch(to);
        }
        if from.patch != to.patch {
            self.send(to);
        }
    }

    fn revert(&mut self, program: &Program, (): ()) {
        self.play(program);
        self.send(program);
    }

    /// On the engine alone: the hardware does not have the patch yet.
    fn preview_note(&mut self, on: bool) {
        let engine = &self.control.engine;
        if on {
            engine.note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
            return;
        }
        // An arpeggio on Hold would play the note on and on.
        if self.holds {
            engine.set_param(ParamId::ArpHold, 0.0);
        }
        engine.note_off(PREVIEW_NOTE);
        if self.holds {
            engine.set_param(ParamId::ArpHold, 1.0);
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

    use synth_chimera::{ParamId, Patch, Program};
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
        let mut player = ChimeraPlayer::new(&control, &Patch::default(), false);
        player.play(&held);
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
        deck.patch.arp.enabled = true;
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
        assert_eq!(played.engine.patch(), &saved.patch);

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
            patch_bar(ui, &mut deck, &mut player, Program::default, |_, _, _| None);
        });
        assert!(!deck.is_browsing());
        assert_eq!(deck.patch, before);
        assert_eq!(deck.store.loaded_path(), None);
        played.play();
        assert_eq!(played.engine.patch(), &before.patch);
    }

    #[test]
    fn undo_and_redo_reach_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        deck.record();
        let before = deck.patch.clone();
        deck.patch.resonator.damping = 0.9;
        let after = deck.patch.clone();

        let mut played = Played::new();
        let control = played.control();
        let mut player = ChimeraPlayer::new(&control, &deck.patch, false);
        deck.undo(&mut player);
        played.play();
        assert_eq!(
            (&deck.patch, played.engine.patch()),
            (&before, &before.patch)
        );
        deck.redo(&mut player);
        played.play();
        assert_eq!((&deck.patch, played.engine.patch()), (&after, &after.patch));
    }

    /// A program that is played again starts its pattern again.
    #[test]
    fn a_pattern_plays_on_through_undo() {
        let mut played = Played::new();
        let control = played.control();
        let before = with_note(48, 0);
        let mut after = with_note(48, 3);
        after.set_param(ParamId::ResonatorDamping, 0.9);
        control.play_program(&before);
        control.engine.run_sequencer(true);
        played.take();
        played.engine.process_interleaved(&mut [0.0; 9_000], 1);
        let mut player = ChimeraPlayer::new(&control, &before, false);
        player.restore(&before, &after);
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
            Program::default(),
        )
    }
}
