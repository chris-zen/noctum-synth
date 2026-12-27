//! How Chimera plays the patches of the desktop host's deck.

use synth_chimera::{ParamId, Patch};
use synth_desktop_core::patches::{PatchPlayer, deck};

use crate::{engine::EngineControl, patch_format::ChimeraPatches};

const PREVIEW_NOTE: u8 = 48;
const PREVIEW_VELOCITY: f32 = 0.8;

/// The live patch with its library, history and browser.
pub type PatchDeck = deck::PatchDeck<ChimeraPatches, ()>;

pub struct ChimeraPlayer<'a> {
    control: &'a EngineControl,
    /// Whether the arpeggiator holds the notes of what plays now.
    holds: bool,
    muted: bool,
}

impl<'a> ChimeraPlayer<'a> {
    /// `patch` is the one that plays now.
    pub fn new(control: &'a EngineControl, patch: &Patch, muted: bool) -> Self {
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

impl PatchPlayer<Patch> for ChimeraPlayer<'_> {
    type View = ();

    fn view(&self) {}

    fn play(&mut self, patch: &Patch) {
        self.holds = holds_notes(patch);
        self.control.play_patch(patch);
    }

    /// Chimera has no MIDI output.
    fn send(&mut self, _patch: &Patch) {}

    fn restore(&mut self, _from: &Patch, to: &Patch) {
        self.play(to);
    }

    fn revert(&mut self, patch: &Patch, (): ()) {
        self.play(patch);
    }

    fn preview_note(&mut self, on: bool) {
        if on {
            self.control.note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
            return;
        }
        // An arpeggio on Hold would play the note on and on.
        if self.holds {
            self.control.set_param(ParamId::ArpHold, 0.0);
        }
        self.control.note_off(PREVIEW_NOTE);
        if self.holds {
            self.control.set_param(ParamId::ArpHold, 1.0);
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

    use synth_chimera::{Patch, SynthEngine, delay_memory_len};
    use synth_desktop_core::{
        config::Entries,
        library::ui::BrowserSettings,
        patches::{PatchPlayer, bar::patch_bar},
    };

    use crate::{
        engine::{EngineAudio, EngineBridge, EngineCommand},
        patch_format::History,
        patch_player::{ChimeraPlayer, PatchDeck},
        patch_store,
    };

    #[test]
    fn the_preview_of_a_held_arpeggio_ends() {
        let mut played = Played::new();
        let control = played.bridge.control.clone();
        let mut held = Patch::default();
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
        assert_eq!(played.engine.patch(), &held);
    }

    #[test]
    fn browsing_plays_each_patch_and_can_go_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        deck.patch.arp.enabled = true;
        let before = deck.patch;

        let mut played = Played::new();
        let control = played.bridge.control.clone();
        let mut player = ChimeraPlayer::new(&control, &deck.patch, true);
        deck.toggle_browser(&mut player);
        deck.step(&mut player, -1);
        let saved = deck.store.load_patch(deck.store.loaded_name()).unwrap();
        assert_ne!(saved, before);
        assert_eq!(deck.patch, saved);
        played.play();
        assert_eq!(played.engine.patch(), &saved);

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
            patch_bar(ui, &mut deck, &mut player, Patch::default, |_, _, _| None);
        });
        assert!(!deck.is_browsing());
        assert_eq!(deck.patch, before);
        assert_eq!(deck.store.loaded_path(), None);
        played.play();
        assert_eq!(played.engine.patch(), &before);
    }

    #[test]
    fn undo_and_redo_reach_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(&dir);
        deck.record();
        let before = deck.patch;
        deck.patch.resonator.damping = 0.9;
        let after = deck.patch;

        let mut played = Played::new();
        let control = played.bridge.control.clone();
        let mut player = ChimeraPlayer::new(&control, &deck.patch, false);
        deck.undo(&mut player);
        played.play();
        assert_eq!((&deck.patch, played.engine.patch()), (&before, &before));
        deck.redo(&mut player);
        played.play();
        assert_eq!((&deck.patch, played.engine.patch()), (&after, &after));
    }

    fn deck(dir: &TempDir) -> PatchDeck {
        PatchDeck::new(
            patch_store::open(dir.path(), &Entries::new()),
            History::load(dir.path()),
            BrowserSettings::default(),
            Patch::default(),
        )
    }

    /// An engine at the other end of the queue.
    struct Played {
        bridge: EngineBridge,
        audio: EngineAudio,
        engine: SynthEngine<Vec<f32>>,
    }

    impl Played {
        fn new() -> Self {
            let bridge = EngineBridge::new();
            let memory = vec![0.0; delay_memory_len(48_000.0)];
            Self {
                audio: bridge.rebind(),
                bridge,
                engine: SynthEngine::new(48_000.0, memory).unwrap(),
            }
        }

        fn play(&mut self) {
            while let Ok(command) = self.audio.commands.pop() {
                match command {
                    EngineCommand::Control(message) => self.engine.handle_control(message),
                    EngineCommand::Patch(patch) => self.engine.apply_patch(&patch),
                }
            }
            // Long enough for any note to die away.
            let mut output = vec![0.0; 48_000 * 4];
            self.engine.process_interleaved(&mut output, 1);
        }
    }
}
