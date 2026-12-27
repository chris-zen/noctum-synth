//! Picking, managing and saving patches: the browser panel and Save As.

use std::time::{Duration, Instant};

use eframe::egui;

use synth_chimera::{ParamId, Patch};
use synth_desktop_core::library::{
    LibraryPath,
    ui::{
        Browser, BrowserAction, BrowserKey, BrowserSettings, Change, Manager, SaveDialog,
        SaveDialogAction, take_browser_keys,
    },
};

use crate::{engine::EngineControl, patches::Patches};

const PREVIEW_NOTE: u8 = 48;
const PREVIEW_VELOCITY: f32 = 0.8;
const PREVIEW_LENGTH: Duration = Duration::from_millis(500);
/// Space at the sides of the panel.
const MARGIN: i8 = 8;

/// The live sound and what goes with it.
pub struct Live<'a> {
    pub patch: &'a mut Patch,
    pub patches: &'a mut Patches,
    pub control: &'a EngineControl,
}

impl Live<'_> {
    fn play(&mut self, patch: Patch) {
        *self.patch = patch;
        for id in ParamId::ALL {
            self.control.set_param(id, patch.param(id));
        }
    }
}

#[derive(Default)]
pub struct PatchBrowser {
    browser: Browser,
    manager: Manager,
    /// The sound from before browsing, while the panel is open.
    before: Option<Before>,
    save_dialog: Option<SaveDialog>,
    /// The browser's keys of this frame.
    keys: Vec<BrowserKey>,
    note_off_at: Option<Instant>,
    /// Why the last load or save failed.
    pub error: Option<String>,
}

struct Before {
    patch: Patch,
    loaded: (Option<LibraryPath>, Option<Patch>),
}

impl PatchBrowser {
    pub fn new(settings: BrowserSettings) -> Self {
        Self {
            browser: Browser::new(settings),
            ..Self::default()
        }
    }

    pub fn settings(&self) -> &BrowserSettings {
        &self.browser.settings
    }

    pub fn is_open(&self) -> bool {
        self.before.is_some()
    }

    /// Takes the browser's keys from the window's input, before anything else
    /// reads them. `typing` is whether a text field has the keyboard.
    pub fn take_keys(&mut self, ctx: &egui::Context, input: &mut egui::RawInput, typing: bool) {
        let searching = Browser::search_has_focus(ctx);
        // Dialogs and menus have their own use for Enter and Esc.
        let busy =
            self.save_dialog.is_some() || self.manager.is_asking() || egui::Popup::is_any_open(ctx);
        if !busy && (!typing || searching) {
            self.keys = take_browser_keys(input, self.is_open(), searching);
        }
    }

    /// Opens or closes the panel if its shortcut was pressed. Returns whether
    /// that opened it.
    pub fn apply_shortcut(&mut self, live: &mut Live<'_>) -> bool {
        if !self.keys.contains(&BrowserKey::Toggle) {
            return false;
        }
        self.keys.retain(|key| *key != BrowserKey::Toggle);
        self.toggle(live);
        self.is_open()
    }

    /// Opens the panel, or closes it on the sound now playing.
    pub fn toggle(&mut self, live: &mut Live<'_>) {
        if self.before.take().is_some() {
            return;
        }
        live.patches.refresh();
        self.browser.opened(&live.patches.snapshot());
        self.before = Some(Before {
            patch: *live.patch,
            loaded: live.patches.loaded_state(),
        });
    }

    /// Writes over the loaded patch, or asks for a name if there is none.
    pub fn save(&mut self, live: &mut Live<'_>) {
        match live.patches.loaded().filter(|path| !path.is_factory()) {
            Some(path) => {
                let path = path.clone();
                self.error = live
                    .patches
                    .save(&path, live.patch)
                    .err()
                    .map(|error| error.to_string());
            }
            None => self.open_save_as(live.patches),
        }
    }

    pub fn open_save_as(&mut self, patches: &mut Patches) {
        patches.refresh();
        let loaded = patches.loaded();
        let name = loaded.map_or("", LibraryPath::name);
        let folder = loaded.map_or_else(LibraryPath::root, LibraryPath::parent);
        self.save_dialog = Some(SaveDialog::new(name, folder));
    }

    /// The panel at the bottom of the window, while it is open.
    pub fn show_panel(&mut self, ui: &mut egui::Ui, live: &mut Live<'_>) {
        if !self.is_open() {
            return;
        }
        let frame = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin {
            left: MARGIN,
            right: MARGIN,
            top: 0,
            bottom: 0,
        });
        egui::Panel::bottom("patch_browser")
            .frame(frame)
            .show_separator_line(false)
            .resizable(false)
            .show_inside(ui, |ui| {
                let snapshot = live.patches.snapshot();
                let loaded = live.patches.loaded().cloned();
                let keys = std::mem::take(&mut self.keys);
                let actions =
                    self.browser
                        .show(ui, &snapshot, loaded.as_ref(), &keys, f32::from(MARGIN));
                for action in actions {
                    self.act(live, action);
                }
            });
    }

    fn act(&mut self, live: &mut Live<'_>, action: BrowserAction) {
        match action {
            BrowserAction::Load { patch, .. } => self.load(live, &patch),
            BrowserAction::Keep => self.before = None,
            BrowserAction::Revert => {
                if let Some(before) = self.before.take() {
                    self.release_preview(live.patch, live.control);
                    live.patches.restore_state(before.loaded);
                    live.play(before.patch);
                }
            }
            BrowserAction::Manage(command) => {
                let changes =
                    self.manager
                        .run(command, &mut live.patches.library, &mut self.browser);
                self.follow(live.patches, changes);
            }
        }
    }

    fn load(&mut self, live: &mut Live<'_>, path: &LibraryPath) {
        match live.patches.load(path) {
            Ok(patch) => {
                self.error = None;
                self.release_preview(live.patch, live.control);
                live.play(patch);
                if self.browser.settings.preview_note {
                    live.control.note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
                    self.note_off_at = Some(Instant::now() + PREVIEW_LENGTH);
                }
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// The dialogs and notices, while there are any.
    pub fn show_dialogs(&mut self, ctx: &egui::Context, live: &mut Live<'_>) {
        let snapshot = live.patches.snapshot();
        let changes = self.manager.show(ctx, &mut live.patches.library, &snapshot);
        self.follow(live.patches, changes);

        let Some(dialog) = &mut self.save_dialog else {
            return;
        };
        let snapshot = live.patches.snapshot();
        match dialog.show(ctx, &snapshot) {
            // Picking a folder alone is not asked for here.
            None | Some(SaveDialogAction::Pick(_)) => {}
            Some(SaveDialogAction::Cancel) => self.save_dialog = None,
            Some(SaveDialogAction::CreateFolder(folder)) => {
                match live.patches.create_folder(&folder) {
                    Ok(created) => dialog.folder_created(created),
                    Err(error) => dialog.failed(error.to_string()),
                }
            }
            Some(SaveDialogAction::Save { patch, .. }) => {
                let another = live.patches.loaded() != Some(&patch);
                match live.patches.save(&patch, live.patch) {
                    Ok(written) => {
                        // Replacing another patch makes it the user's.
                        if another {
                            live.patches.library.unmark_ai_made(&written);
                        }
                        self.save_dialog = None;
                        self.error = None;
                    }
                    Err(error) => dialog.failed(error.to_string()),
                }
            }
        }
    }

    /// Ends the preview note when it is due: call once a frame, with the sound
    /// now playing.
    pub fn tick(&mut self, patch: &Patch, control: &EngineControl) {
        if self.note_off_at.is_some_and(|at| at <= Instant::now()) {
            self.release_preview(patch, control);
        }
    }

    fn follow(&mut self, patches: &mut Patches, changes: Option<Vec<Change>>) {
        let Some(changes) = changes else {
            return;
        };
        for change in &changes {
            patches.follow(change);
            self.browser.follow(change);
        }
        patches.refresh();
    }

    /// `patch` is the sound that the preview note plays.
    fn release_preview(&mut self, patch: &Patch, control: &EngineControl) {
        if self.note_off_at.take().is_none() {
            return;
        }
        // An arpeggio on Hold would play the note on and on.
        let holds = patch.arp.enabled && patch.arp.hold;
        if holds {
            control.set_param(ParamId::ArpHold, 0.0);
        }
        control.note_off(PREVIEW_NOTE);
        if holds {
            control.set_param(ParamId::ArpHold, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use synth_chimera::{ResonatorEngine, delay_memory_len};

    use super::*;
    use crate::engine::{EngineAudio, create_engine_bridge};

    #[test]
    fn the_preview_of_a_held_arpeggio_ends() {
        let (mut audio, bridge): (EngineAudio, _) = create_engine_bridge();
        let memory = vec![0.0; delay_memory_len(48_000.0)];
        let mut engine = synth_chimera::SynthEngine::new(48_000.0, memory).unwrap();
        let mut patch = Patch::default();
        patch.arp.enabled = true;
        patch.arp.hold = true;
        engine.apply_patch(&patch);
        let mut browser = PatchBrowser::default();
        let mut play = |engine: &mut synth_chimera::SynthEngine<Vec<f32>>| {
            while let Ok(message) = audio.control.pop() {
                engine.handle_control(message);
            }
            // Long enough for any note to die away.
            let mut output = vec![0.0; 48_000 * 4];
            engine.process_interleaved(&mut output, 1);
        };

        bridge.control.note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
        browser.note_off_at = Some(Instant::now());
        play(&mut engine);
        assert!(engine.is_sounding());
        browser.tick(&patch, &bridge.control);
        play(&mut engine);
        assert!(!engine.is_sounding());
        assert_eq!(engine.patch(), &patch);
    }

    #[test]
    fn browsing_plays_each_patch_and_can_go_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        let mut saved = Patch::default();
        saved.resonator.engine = ResonatorEngine::Modal;
        let path = LibraryPath::parse("Bell").unwrap();
        patches.save(&path, &saved).unwrap();
        patches.restore_state((None, None));

        let (mut audio, bridge): (EngineAudio, _) = create_engine_bridge();
        let memory = vec![0.0; delay_memory_len(48_000.0)];
        let mut engine = synth_chimera::SynthEngine::new(48_000.0, memory).unwrap();
        let mut patch = Patch::default();
        let mut browser = PatchBrowser::default();
        let mut live = Live {
            patch: &mut patch,
            patches: &mut patches,
            control: &bridge.control,
        };
        let mut played = |engine: &mut synth_chimera::SynthEngine<Vec<f32>>| {
            while let Ok(message) = audio.control.pop() {
                engine.handle_control(message);
            }
            *engine.patch()
        };

        browser.toggle(&mut live);
        browser.act(
            &mut live,
            BrowserAction::Load {
                patch: path.clone(),
                list: Vec::new(),
            },
        );
        assert_eq!(*live.patch, saved);
        assert_eq!(live.patches.loaded(), Some(&path));
        assert_eq!(played(&mut engine), saved);

        browser.act(&mut live, BrowserAction::Revert);
        assert!(!browser.is_open());
        assert_eq!(*live.patch, Patch::default());
        assert_eq!(live.patches.loaded(), None);
        assert_eq!(played(&mut engine), Patch::default());
    }
}
