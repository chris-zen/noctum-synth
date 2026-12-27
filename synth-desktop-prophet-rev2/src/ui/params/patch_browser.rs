//! Picking and managing patches: the browser panel, stepping to the next one,
//! and Save As.
//!
//! A patch passed by while browsing only sounds. It enters the history once it
//! is edited or stopped on, and reaches the MIDI output once it is rested on,
//! so that going through many is quick and leaves no trace.

use std::time::{Duration, Instant};

use eframe::egui;

use synth_desktop_core::{
    library::{
        LibraryPath,
        ui::{
            Browser, BrowserAction, BrowserKey, BrowserSettings, Change, Item, Manager, SaveDialog,
            SaveDialogAction, take_browser_keys,
        },
    },
    patches::{PatchFormat, history::Source},
};
use synth_prophet::rev2::{LayerId, Program, midi::ProgramTarget};

use crate::{
    engine::{MidiProgram, SynthEngineControl},
    patch_format::{History, Rev2Patches},
    patch_store::PatchManager,
};

/// How long on a patch before the MIDI output is sent it.
const MIDI_REST: Duration = Duration::from_millis(250);
/// How long on a patch stepped to with the arrows before it is stopped on.
const STEP_REST: Duration = Duration::from_secs(3);
const PREVIEW_NOTE: u8 = 60;
const PREVIEW_VELOCITY: f32 = 0.8;
const PREVIEW_LENGTH: Duration = Duration::from_millis(500);

/// The live program and what goes with it.
pub(crate) struct LivePatch<'a> {
    pub patch: &'a mut Program,
    pub edit_layer: &'a mut LayerId,
    pub patch_mgr: &'a mut PatchManager,
    pub engine: &'a SynthEngineControl,
    pub history: &'a mut History,
    pub muted: bool,
}

impl LivePatch<'_> {
    /// Keeps what was changed since the last look, before it is replaced.
    fn record(&mut self) {
        self.history
            .observe(self.patch, &self.patch_mgr.loaded_name, Source::User);
    }
}

#[derive(Default)]
pub(crate) struct PatchBrowser {
    browser: Browser,
    manager: Manager,
    /// The sound from before browsing, while the panel is open.
    before: Option<Before>,
    save_dialog: Option<SaveDialog>,
    /// The browser's keys of this frame.
    keys: Vec<BrowserKey>,
    send_at: Option<Instant>,
    settle_at: Option<Instant>,
    note_off_at: Option<Instant>,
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

    /// Opens or closes the panel if its shortcut was pressed.
    pub fn apply_shortcut(&mut self, live: &mut LivePatch<'_>) {
        if self.keys.contains(&BrowserKey::Toggle) {
            self.keys.retain(|key| *key != BrowserKey::Toggle);
            self.toggle(live);
        }
    }

    pub fn toggle(&mut self, live: &mut LivePatch<'_>) {
        if self.is_open() {
            self.keep(live.history);
            return;
        }
        live.record();
        live.patch_mgr.refresh();
        self.browser.opened(&live.patch_mgr.snapshot());
        self.before = Some(Before {
            patch: live.patch.clone(),
            edit_layer: *live.edit_layer,
            loaded_name: live.patch_mgr.loaded_name.clone(),
            baseline: live.patch_mgr.baseline.clone(),
        });
    }

    /// Closes the panel on the sound now playing.
    pub fn keep(&mut self, history: &mut History) {
        if self.before.take().is_some() {
            history.settle();
        }
    }

    /// Loads the next or previous patch, as the arrows of the patch bar do.
    pub fn step(&mut self, live: &mut LivePatch<'_>, delta: isize) {
        live.patch_mgr.refresh();
        if let Some(path) = live.patch_mgr.adjacent_patch_name(delta) {
            self.load(live, &path);
        }
    }

    /// Shows what a MIDI Program Change loaded; the engine plays it already. The
    /// MIDI output is not sent it, nor a patch from before that still waits for
    /// that, as the answer to either could start a loop.
    pub fn show_midi_program(&mut self, live: &mut LivePatch<'_>, loaded: MidiProgram) {
        let MidiProgram {
            target,
            path,
            program,
        } = loaded;
        live.record();
        self.release_preview(live.engine);
        self.send_at = None;
        match target {
            ProgramTarget::Whole => {
                *live.patch = program;
                *live.edit_layer = LayerId::A;
                if live.patch_mgr.existing(&path).is_none() {
                    live.patch_mgr.refresh();
                }
                live.patch_mgr.set_loaded_patch(path.as_str(), live.patch);
            }
            ProgramTarget::Layer(layer) => {
                let before = live.patch.clone();
                *live.patch.layer_mut(layer) = program.patch.layer_a;
                *live.patch.patterns.layer_mut(layer) = program.patterns.layer_a;
                live.patch_mgr.set_mixed(before);
            }
        }
        live.history
            .audition(live.patch, &live.patch_mgr.loaded_name);
        self.settle_at = (!self.is_open()).then(|| Instant::now() + STEP_REST);
    }

    /// The browser, at the bottom of a frame with `margin` at its sides.
    pub fn show_panel(&mut self, ui: &mut egui::Ui, live: &mut LivePatch<'_>, margin: f32) {
        if !self.is_open() {
            return;
        }
        let snapshot = live.patch_mgr.snapshot();
        let loaded = live.patch_mgr.loaded_path();
        let keys = std::mem::take(&mut self.keys);
        let actions = self
            .browser
            .show(ui, &snapshot, loaded.as_ref(), &keys, margin);
        for action in actions {
            match action {
                BrowserAction::Load { patch, list } => {
                    live.patch_mgr.set_browse_list(list);
                    self.load(live, patch.as_str());
                }
                BrowserAction::Keep => self.keep(live.history),
                BrowserAction::Revert => self.revert(live),
                BrowserAction::Manage(command) => {
                    let changes =
                        self.manager
                            .run(command, &mut live.patch_mgr.library, &mut self.browser);
                    self.follow(live, changes);
                }
            }
        }
    }

    pub fn open_save_as(&mut self, patch: &Program, patch_mgr: &mut PatchManager) {
        patch_mgr.refresh();
        let name = match patch_mgr.loaded_path() {
            Some(path) => path.name().to_owned(),
            None => Rev2Patches::title(patch).trim().to_owned(),
        };
        self.save_dialog = Some(SaveDialog::new(&name, patch_mgr.save_folder()));
    }

    /// The dialogs and notices, while there are any.
    pub fn show_dialogs(&mut self, ctx: &egui::Context, live: &mut LivePatch<'_>) {
        let snapshot = live.patch_mgr.snapshot();
        let changes = self
            .manager
            .show(ctx, &mut live.patch_mgr.library, &snapshot);
        self.follow(live, changes);
        self.show_save_as(ctx, live);
    }

    fn show_save_as(&mut self, ctx: &egui::Context, live: &mut LivePatch<'_>) {
        let Some(dialog) = &mut self.save_dialog else {
            return;
        };
        let snapshot = live.patch_mgr.snapshot();
        match dialog.show(ctx, &snapshot) {
            // Picking a folder alone is not asked for here.
            None | Some(SaveDialogAction::Pick(_)) => {}
            Some(SaveDialogAction::Cancel) => self.save_dialog = None,
            Some(SaveDialogAction::CreateFolder(folder)) => {
                match live.patch_mgr.create_folder(&folder) {
                    Ok(created) => dialog.folder_created(created),
                    Err(error) => dialog.failed(error.to_string()),
                }
            }
            Some(SaveDialogAction::Save { patch, .. }) => {
                match live.patch_mgr.save_as(&patch, live.patch) {
                    Ok(_) => self.save_dialog = None,
                    Err(error) => dialog.failed(error.to_string()),
                }
            }
        }
    }

    /// Takes in what was done to the library, if anything was.
    fn follow(&mut self, live: &mut LivePatch<'_>, changes: Option<Vec<Change>>) {
        let Some(changes) = changes else {
            return;
        };
        for change in &changes {
            live.patch_mgr.follow(change);
        }
        self.library_changed(&changes);
        live.patch_mgr.refresh();
    }

    /// Keeps the browser's own names up with what was moved or trashed.
    pub fn library_changed(&mut self, changes: &[Change]) {
        for change in changes {
            if let Some(before) = &mut self.before {
                before.follow(change);
            }
            self.browser.follow(change);
        }
    }

    /// Does what waits for a moment: call once a frame.
    pub fn tick(&mut self, ctx: &egui::Context, live: &mut LivePatch<'_>) {
        let now = Instant::now();
        if due(&mut self.send_at, now) {
            let _ = live.engine.send_midi_program(live.patch);
        }
        if due(&mut self.settle_at, now) && !self.is_open() {
            live.history.settle();
        }
        if due(&mut self.note_off_at, now) {
            live.engine.preview_note_off(PREVIEW_NOTE);
        }
        let next = [self.send_at, self.settle_at, self.note_off_at]
            .into_iter()
            .flatten()
            .min();
        if let Some(next) = next {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    fn load(&mut self, live: &mut LivePatch<'_>, path: &str) {
        live.record();
        let loaded = match live.patch_mgr.load_patch(path) {
            Ok(loaded) => loaded,
            Err(error) => {
                live.patch_mgr.load_error = Some(error);
                return;
            }
        };
        self.release_preview(live.engine);
        *live.patch = loaded;
        *live.edit_layer = LayerId::A;
        live.engine.load_program_unsent(live.patch);
        if live.muted {
            live.engine.mute_all_layers();
        }
        live.patch_mgr.set_loaded_patch(path, live.patch);
        live.history
            .audition(live.patch, &live.patch_mgr.loaded_name);
        let now = Instant::now();
        self.send_at = Some(now + MIDI_REST);
        self.settle_at = (!self.is_open()).then(|| now + STEP_REST);
        if self.is_open() && self.browser.settings.preview_note && !live.muted {
            live.engine.preview_note_on(PREVIEW_NOTE, PREVIEW_VELOCITY);
            self.note_off_at = Some(now + PREVIEW_LENGTH);
        }
    }

    /// Closes the panel on the sound from before it was opened.
    fn revert(&mut self, live: &mut LivePatch<'_>) {
        let Some(before) = self.before.take() else {
            return;
        };
        self.release_preview(live.engine);
        if live.patch_mgr.loaded_name == before.loaded_name {
            live.history.settle();
            return;
        }
        live.record();
        live.history.settle();
        *live.patch = before.patch;
        *live.edit_layer = before.edit_layer;
        live.patch_mgr.loaded_name = before.loaded_name;
        live.patch_mgr.baseline = before.baseline;
        self.send_at = None;
        live.engine
            .reload_program_preserving_edit(live.patch, *live.edit_layer, live.muted);
    }

    fn release_preview(&mut self, engine: &SynthEngineControl) {
        if self.note_off_at.take().is_some() {
            engine.preview_note_off(PREVIEW_NOTE);
        }
    }
}

struct Before {
    patch: Program,
    edit_layer: LayerId,
    loaded_name: String,
    baseline: Option<Program>,
}

impl Before {
    fn follow(&mut self, change: &Change) {
        let Ok(path) = LibraryPath::parse(&self.loaded_name) else {
            return;
        };
        match change.follow(&Item::patch(path)) {
            Some(path) => self.loaded_name = path.to_string(),
            None => {
                self.loaded_name.clear();
                self.baseline = None;
            }
        }
    }
}

/// Whether the time at `at` has come; if so it is cleared.
fn due(at: &mut Option<Instant>, now: Instant) -> bool {
    at.take_if(|at| *at <= now).is_some()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use eframe::egui;
    use tempfile::TempDir;

    use synth_core::sequencer::{PatternEdit, RowSettings};
    use synth_desktop_core::{library::LibraryPath, patches::history::Source};
    use synth_prophet::rev2::{LayerId, LayerMode, Patch, Program, midi::ProgramTarget};

    use crate::{
        engine::{MidiProgram, SynthEngineBridge, create_synth_engine_bridge},
        patch_format::History,
        patch_store::PatchManager,
        ui::params::{
            history_panel,
            patch_browser::{LivePatch, PatchBrowser},
        },
    };

    const MINE: &str = "Mine/Bass";
    const FACTORY: &str = "Factory/Prophet-Rev2/Bank 1/F1-001-Pad";

    #[test]
    fn a_whole_program_by_midi_is_the_loaded_patch() {
        let mut app = Fixture::new();
        app.edit_layer = LayerId::B;
        app.show(ProgramTarget::Whole);

        assert_eq!(app.patch_mgr.loaded_name, FACTORY);
        assert_eq!(app.edit_layer, LayerId::A);
        assert_eq!(app.patch.mode, LayerMode::Split);
        assert!(!app.patch_mgr.is_program_modified(&app.patch));
    }

    #[test]
    fn a_layer_by_midi_leaves_the_rest_and_save_asks_for_a_name() {
        let mut app = Fixture::new();
        app.edit_layer = LayerId::B;
        app.patch.layer_a.filter.cutoff = 321.0;
        let before = app.patch.clone();
        app.show(ProgramTarget::Layer(LayerId::B));

        assert_eq!(app.patch.layer_b.filter.resonance, 0.9);
        assert!(app.patch.patterns.layer_b.has_rows());
        assert_eq!(app.patch.layer_a.filter.cutoff, 321.0);
        assert_eq!(app.patch.patterns.layer_a, before.patterns.layer_a);
        assert_eq!(app.patch.mode, before.mode);
        assert_eq!(app.edit_layer, LayerId::B);

        assert!(app.patch_mgr.is_program_modified(&app.patch));
        assert_eq!(app.patch_mgr.save_in_place(), None);

        // Also after a restart.
        app.patch_mgr.save_program_autosave(&app.patch);
        let mut again = PatchManager::at(app.root.path());
        let (patch, name, baseline) = again.load_autosave().unwrap();
        again.restore_autosave_metadata(&name, baseline);
        assert!(again.is_program_modified(&patch));
        assert_eq!(again.save_in_place(), None);
    }

    #[test]
    fn one_undo_brings_back_the_edits_that_a_program_change_replaced() {
        let targets = [ProgramTarget::Whole, ProgramTarget::Layer(LayerId::A)];
        for target in targets {
            let mut app = Fixture::new();
            app.patch.layer_a.filter.cutoff = 321.0;
            // Several changes in a row count as one, like browsing.
            app.show(target);
            app.show(ProgramTarget::Layer(LayerId::B));
            app.undo();
            assert_eq!(app.patch.layer_a.filter.cutoff, 321.0);
            assert_eq!(app.patch.mode, LayerMode::Normal);
            assert_eq!(app.patch_mgr.loaded_name, MINE);
            assert!(app.patch_mgr.is_program_modified(&app.patch));
        }
    }

    #[test]
    fn one_undo_brings_back_an_edit_of_the_same_program() {
        let mut app = Fixture::new();
        app.show(ProgramTarget::Whole);
        app.history.settle();
        app.look();
        app.patch.layer_a.filter.cutoff = 321.0;
        app.look();
        app.show(ProgramTarget::Whole);
        assert_ne!(app.patch.layer_a.filter.cutoff, 321.0);
        app.undo();
        assert_eq!(app.patch.layer_a.filter.cutoff, 321.0);
    }

    #[test]
    fn a_patch_waiting_to_be_sent_is_not_sent_after_a_program_change() {
        let mut app = Fixture::new();
        app.browser.send_at = Some(Instant::now());
        app.show(ProgramTarget::Whole);
        std::thread::sleep(Duration::from_millis(1));
        app.with_live(|browser, live| browser.tick(&egui::Context::default(), live));
        assert!(app.bridge.control.midi_output().cached_program().is_none());
    }

    /// The parts of the app that hold the live program, with the patch
    /// [`MINE`] loaded.
    struct Fixture {
        root: TempDir,
        bridge: SynthEngineBridge,
        patch: Program,
        edit_layer: LayerId,
        patch_mgr: PatchManager,
        history: History,
        browser: PatchBrowser,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let mut patch_mgr = PatchManager::at(root.path());
            let patch = Program::default();
            let mine = LibraryPath::parse(MINE).unwrap();
            patch_mgr.save_program(&mine, &patch).unwrap();
            let factory = LibraryPath::parse(FACTORY).unwrap();
            patch_mgr.import(&factory, &stored()).unwrap();
            let mut app = Self {
                root,
                bridge: create_synth_engine_bridge(1).1,
                patch,
                edit_layer: LayerId::A,
                patch_mgr,
                history: History::default(),
                browser: PatchBrowser::default(),
            };
            app.look();
            app
        }

        fn show(&mut self, target: ProgramTarget) {
            let loaded = MidiProgram {
                target,
                path: LibraryPath::parse(FACTORY).unwrap(),
                program: stored(),
            };
            self.with_live(|browser, live| browser.show_midi_program(live, loaded));
            self.look();
        }

        /// What the app does once per frame.
        fn look(&mut self) {
            self.history
                .observe(&self.patch, &self.patch_mgr.loaded_name, Source::User);
        }

        fn undo(&mut self) {
            history_panel::step(
                &mut self.history,
                false,
                &mut self.patch,
                &mut self.patch_mgr,
                self.edit_layer,
                &self.bridge.control,
                false,
            );
        }

        fn with_live(&mut self, act: impl FnOnce(&mut PatchBrowser, &mut LivePatch<'_>)) {
            act(
                &mut self.browser,
                &mut LivePatch {
                    patch: &mut self.patch,
                    edit_layer: &mut self.edit_layer,
                    patch_mgr: &mut self.patch_mgr,
                    engine: &self.bridge.control,
                    history: &mut self.history,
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
