//! The live patch and all that goes with it: its library, its history, and the
//! browser over both.
//!
//! [`PatchDeck`] owns the patch. The instrument reads and edits it in place,
//! and hears from the deck, through its [`PatchPlayer`], when the deck replaces
//! it. Call [`PatchDeck::record`] once a frame for the history, and
//! [`PatchDeck::tick`] for what waits.
//!
//! A patch passed by while browsing only sounds. It enters the history once it
//! is edited or stopped on, and reaches the MIDI output once it is rested on,
//! so that going through many is quick and leaves no trace.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::{
    library::{
        ItemKind,
        ui::{
            Browser, BrowserAction, BrowserKey, BrowserSettings, Change, Command, Manager,
            SaveDialog, SaveDialogAction, take_browser_keys,
        },
    },
    patches::{
        PatchFormat, PatchPlayer,
        history::{History, Restored, Source},
        history_list::history_list,
        store::{LoadedPatch, PatchStore},
    },
};

/// How long on a patch before the MIDI output is sent it.
const SEND_REST: Duration = Duration::from_millis(250);
/// How long on a patch stepped to with the arrows before it is stopped on.
const STEP_REST: Duration = Duration::from_secs(3);
const PREVIEW_LENGTH: Duration = Duration::from_millis(500);

/// `V` is the player's [`PatchPlayer::View`].
pub struct PatchDeck<F: PatchFormat, V> {
    /// The live patch.
    pub patch: F::Patch,
    pub store: PatchStore<F>,
    pub history: History<F>,
    /// Whether the history list is on screen; [`Self::show_history`] draws it.
    pub history_open: bool,
    browser: Browser,
    manager: Manager,
    /// The sound from before browsing, while the panel is open.
    before: Option<Before<F::Patch, V>>,
    save_dialog: Option<SaveDialog>,
    /// The browser's keys of this frame.
    keys: Vec<BrowserKey>,
    send_at: Option<Instant>,
    settle_at: Option<Instant>,
    note_off_at: Option<Instant>,
}

impl<F: PatchFormat, V> PatchDeck<F, V> {
    /// The patch as the app last left it, from the autosave of `store`, or
    /// `fallback`. It is not played: the instrument does that.
    pub fn new(
        mut store: PatchStore<F>,
        history: History<F>,
        browser: BrowserSettings,
        fallback: F::Patch,
    ) -> Self {
        let patch = match store.load_autosave() {
            Some((patch, loaded_name, baseline)) => {
                store.restore_autosave_metadata(&loaded_name, baseline);
                patch
            }
            None => fallback,
        };
        Self {
            patch,
            store,
            history,
            history_open: false,
            browser: Browser::new(browser),
            manager: Manager::default(),
            before: None,
            save_dialog: None,
            keys: Vec::new(),
            send_at: None,
            settle_at: None,
            note_off_at: None,
        }
    }

    /// Keeps what the user changed since the last look.
    pub fn record(&mut self) {
        self.record_labelled(None);
    }

    /// As [`Self::record`], with a label that says it better than the values
    /// that changed. Such an entry never merges with another.
    pub fn record_labelled(&mut self, label: Option<&str>) {
        self.history
            .observe_labelled(&self.patch, self.store.loaded_name(), Source::User, label);
    }

    /// Changes the patch and keeps it out of the history, for what is chosen while
    /// playing. The next change that is kept brings it in.
    pub fn change_unrecorded(&mut self, change: impl FnOnce(&mut F::Patch)) {
        self.record();
        change(&mut self.patch);
        self.history.overlook(&self.patch);
    }

    /// Writes the autosave, and the history if it changed.
    pub fn persist(&mut self) {
        self.store.save_autosave(&self.patch);
        self.history.save();
    }

    pub fn undo(&mut self, player: &mut impl PatchPlayer<F::Patch>) {
        self.go_back(player, History::undo);
    }

    pub fn redo(&mut self, player: &mut impl PatchPlayer<F::Patch>) {
        self.go_back(player, History::redo);
    }

    /// The list of earlier states, to go back to one of them.
    pub fn show_history(&mut self, ui: &mut egui::Ui, player: &mut impl PatchPlayer<F::Patch>) {
        if let Some(id) = history_list(ui, &mut self.history) {
            self.go_back(player, |history| history.go_to(id));
        }
    }

    pub fn browser_settings(&self) -> &BrowserSettings {
        &self.browser.settings
    }

    pub fn is_browsing(&self) -> bool {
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
            self.keys = take_browser_keys(input, self.is_browsing(), searching);
        }
    }

    /// Opens or closes the browser if its shortcut was pressed.
    pub fn apply_browser_shortcut(&mut self, player: &mut impl PatchPlayer<F::Patch, View = V>) {
        if self.keys.contains(&BrowserKey::Toggle) {
            self.keys.retain(|key| *key != BrowserKey::Toggle);
            self.toggle_browser(player);
        }
    }

    pub fn toggle_browser(&mut self, player: &mut impl PatchPlayer<F::Patch, View = V>) {
        if self.is_browsing() {
            self.keep_browsed();
            return;
        }
        self.record();
        self.store.refresh();
        self.browser.opened(&self.store.snapshot());
        self.before = Some(Before {
            patch: self.patch.clone(),
            view: player.view(),
            loaded: self.store.loaded_state(),
        });
    }

    /// Closes the browser, if open, on the sound now playing.
    pub fn keep_browsed(&mut self) {
        if self.before.take().is_some() {
            self.history.settle();
        }
    }

    /// Starts from `patch`, as Init does: it is played and sent to the MIDI
    /// output, and is in the library under no name.
    pub fn init(&mut self, player: &mut impl PatchPlayer<F::Patch>, patch: F::Patch) {
        self.record();
        self.patch = patch;
        player.play(&self.patch);
        player.send(&self.patch);
        self.store.set_loaded_patch("", &self.patch);
    }

    /// As [`Self::init`] for a patch that came from a device: it is not sent to
    /// the MIDI output, which may lead back there.
    pub fn receive(&mut self, player: &mut impl PatchPlayer<F::Patch>, patch: F::Patch) {
        self.record();
        self.patch = patch;
        player.play(&self.patch);
        self.store.set_loaded_patch("", &self.patch);
    }

    /// Loads the next or previous patch, as the arrows of a patch bar do.
    pub fn step(&mut self, player: &mut impl PatchPlayer<F::Patch>, delta: isize) {
        self.store.refresh();
        if let Some(path) = self.store.adjacent_patch_name(delta) {
            self.load(player, &path);
        }
    }

    /// Takes in a patch, or part of one, that the instrument loaded by itself
    /// and plays already, as on a MIDI Program Change. `change` puts it into
    /// the patch and notes in the store what is loaded now. The MIDI output is
    /// not sent it, nor a patch from before that still waits for that, as the
    /// answer to either could start a loop.
    pub fn show_playing<P: PatchPlayer<F::Patch>>(
        &mut self,
        player: &mut P,
        change: impl FnOnce(&mut P, &mut F::Patch, &mut PatchStore<F>),
    ) {
        self.record();
        self.release_preview(player);
        self.send_at = None;
        change(player, &mut self.patch, &mut self.store);
        self.history.audition(&self.patch, self.store.loaded_name());
        self.settle_at = (!self.is_browsing()).then(|| Instant::now() + STEP_REST);
    }

    /// The browser while it is open, at the bottom of a frame with `margin` at
    /// its sides.
    pub fn show_browser(
        &mut self,
        ui: &mut egui::Ui,
        player: &mut impl PatchPlayer<F::Patch, View = V>,
        margin: f32,
    ) {
        if !self.is_browsing() {
            return;
        }
        let snapshot = self.store.snapshot();
        let loaded = self.store.loaded_path();
        let keys = std::mem::take(&mut self.keys);
        let actions = self
            .browser
            .show(ui, &snapshot, loaded.as_ref(), &keys, margin);
        self.act(player, actions);
    }

    fn act(
        &mut self,
        player: &mut impl PatchPlayer<F::Patch, View = V>,
        actions: Vec<BrowserAction>,
    ) {
        let mut load_error = None;
        for action in actions {
            match action {
                BrowserAction::Load { patch, list } => {
                    self.store.set_browse_list(list);
                    self.store.last_error = None;
                    self.load(player, patch.as_str());
                    load_error.clone_from(&self.store.last_error);
                }
                BrowserAction::Keep => self.keep_browsed(),
                BrowserAction::Revert => self.revert(player),
                BrowserAction::Manage(command) => self.manage(command),
            }
        }
        // A click on a patch also ends a rename, whose success must not hide
        // that the patch did not load.
        if self.store.last_error.is_none() {
            self.store.last_error = load_error;
        }
    }

    /// What Save does: writes over the loaded patch, or asks for a name where it
    /// may not. A failure is left in the store's `last_error`.
    pub fn save(&mut self) {
        let Some(path) = self.store.save_in_place() else {
            self.open_save_as();
            return;
        };
        if let Err(error) = self.store.save(&path, &self.patch) {
            let library = &self.store.library;
            let why = library.failure("save", ItemKind::Patch, &path, &error);
            self.store.last_error = Some(why);
        }
    }

    pub fn open_save_as(&mut self) {
        self.store.last_error = None;
        self.store.refresh();
        let name = match self.store.loaded_path() {
            Some(path) => path.name().to_owned(),
            None => F::title(&self.patch).trim().to_owned(),
        };
        self.save_dialog = Some(SaveDialog::new(&name, self.store.save_folder()));
    }

    /// The dialogs and notices, while there are any.
    pub fn show_dialogs(&mut self, ctx: &egui::Context) {
        let snapshot = self.store.snapshot();
        let changes = self.manager.show(ctx, &mut self.store.library, &snapshot);
        self.follow(changes);
        self.show_save_as(ctx);
    }

    /// Keeps the browser's own names up with what was moved or trashed by
    /// something else than the browser, once the store has followed it.
    pub fn library_changed(&mut self, changes: &[Change]) {
        for change in changes {
            if let Some(before) = &mut self.before {
                before.loaded.follow(change);
            }
            self.browser.follow(change);
        }
    }

    /// Does what waits for a moment: call once a frame.
    pub fn tick(&mut self, ctx: &egui::Context, player: &mut impl PatchPlayer<F::Patch>) {
        let now = Instant::now();
        if due(&mut self.send_at, now) {
            player.send(&self.patch);
        }
        if due(&mut self.settle_at, now) && !self.is_browsing() {
            self.history.settle();
        }
        if due(&mut self.note_off_at, now) {
            player.preview_note(false);
        }
        let next = [self.send_at, self.settle_at, self.note_off_at]
            .into_iter()
            .flatten()
            .min();
        if let Some(next) = next {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    /// Plays the patch that `pick` takes from the history.
    fn go_back(
        &mut self,
        player: &mut impl PatchPlayer<F::Patch>,
        pick: impl FnOnce(&mut History<F>) -> Option<Restored<F::Patch>>,
    ) {
        // What was changed since the last look belongs in the history first,
        // and so does a patch stepped to and not yet stopped on.
        self.history.settle();
        self.record();
        let Some(restored) = pick(&mut self.history) else {
            return;
        };
        let previous = std::mem::replace(&mut self.patch, restored.patch);
        self.store
            .restore_loaded_name(&restored.loaded_name, &self.patch);
        player.restore(&previous, &self.patch);
    }

    fn show_save_as(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.save_dialog else {
            return;
        };
        let snapshot = self.store.snapshot();
        match dialog.show(ctx, &snapshot) {
            // Picking a folder alone is not asked for here.
            None | Some(SaveDialogAction::Pick(_)) => {}
            Some(SaveDialogAction::Cancel) => self.save_dialog = None,
            Some(SaveDialogAction::CreateFolder(folder)) => {
                match self.store.create_folder(&folder) {
                    Ok(created) => dialog.folder_created(created),
                    Err(error) => dialog.failed(error.to_string()),
                }
            }
            Some(SaveDialogAction::Save { patch, .. }) => {
                match self.store.save_as(&patch, &self.patch) {
                    Ok(_) => self.save_dialog = None,
                    Err(error) => {
                        let library = &self.store.library;
                        dialog.failed(library.failure("save", ItemKind::Patch, &patch, &error));
                    }
                }
            }
        }
    }

    fn manage(&mut self, command: Command) {
        let changes = self
            .manager
            .run(command, &mut self.store.library, &mut self.browser);
        self.follow(changes);
    }

    /// Takes in what was done to the library, if anything was, and what failed.
    fn follow(&mut self, changes: Option<Vec<Change>>) {
        let failure = self.manager.take_failure();
        // Something was tried, so what failed before is old news.
        if changes.is_some() || failure.is_some() {
            self.store.last_error = failure;
        }
        let Some(changes) = changes else {
            return;
        };
        for change in &changes {
            self.store.follow(change);
        }
        self.library_changed(&changes);
        self.store.refresh();
    }

    fn load(&mut self, player: &mut impl PatchPlayer<F::Patch>, path: &str) {
        self.record();
        let loaded = match self.store.load_patch(path) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.store.last_error = Some(error);
                return;
            }
        };
        self.release_preview(player);
        self.patch = loaded;
        player.play(&self.patch);
        self.store.set_loaded_patch(path, &self.patch);
        self.history.audition(&self.patch, self.store.loaded_name());
        let now = Instant::now();
        self.send_at = Some(now + SEND_REST);
        self.settle_at = (!self.is_browsing()).then(|| now + STEP_REST);
        if self.is_browsing() && self.browser.settings.preview_note && !player.muted() {
            player.preview_note(true);
            self.note_off_at = Some(now + PREVIEW_LENGTH);
        }
    }

    /// Closes the browser on the sound from before it was opened.
    fn revert(&mut self, player: &mut impl PatchPlayer<F::Patch, View = V>) {
        let Some(before) = self.before.take() else {
            return;
        };
        self.release_preview(player);
        if self.store.loaded_name() == before.loaded.name() {
            self.history.settle();
            return;
        }
        self.record();
        self.history.settle();
        self.patch = before.patch;
        self.store.restore_loaded_state(before.loaded);
        self.send_at = None;
        player.revert(&self.patch, before.view);
    }

    fn release_preview(&mut self, player: &mut impl PatchPlayer<F::Patch>) {
        if self.note_off_at.take().is_some() {
            player.preview_note(false);
        }
    }
}

struct Before<P, V> {
    patch: P,
    view: V,
    loaded: LoadedPatch<P>,
}

/// Whether the time at `at` has come; if so it is cleared.
fn due(at: &mut Option<Instant>, now: Instant) -> bool {
    at.take_if(|at| *at <= now).is_some()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use eframe::egui;

    use crate::{
        library::{
            LibraryPath,
            ui::{BrowserAction, Command, Item},
        },
        patches::test_patches::{Recorder, TestPatch, deck},
    };

    #[test]
    fn browsed_patches_play_unsent_until_rested_on_and_esc_goes_back() {
        let (_root, mut deck) = deck();
        let mut player = Recorder::new(3);
        deck.toggle_browser(&mut player);

        deck.load(&mut player, "Bright");
        assert_eq!(deck.store.loaded_name(), "Bright");
        assert_eq!(player.calls, ["play 900"]);

        // Rested on long enough.
        deck.send_at = Some(Instant::now());
        deck.tick(&egui::Context::default(), &mut player);
        assert_eq!(player.calls, ["play 900", "send 900"]);

        player.view = 5;
        deck.revert(&mut player);
        assert!(!deck.is_browsing());
        assert_eq!(deck.patch.cutoff, 2000.0);
        assert_eq!(deck.store.loaded_name(), "");
        assert_eq!(player.calls.last().unwrap(), "revert 2000 view 3");
        assert_eq!(deck.history.entries().len(), 1);
    }

    #[test]
    fn what_the_instrument_loads_itself_drops_a_send_still_waiting() {
        let (_root, mut deck) = deck();
        let mut player = Recorder::new(0);
        deck.load(&mut player, "Bright");

        deck.show_playing(&mut player, |_, patch, store| {
            patch.cutoff = 500.0;
            store.set_loaded_patch("", patch);
        });
        assert!(deck.send_at.is_none());
        assert_eq!(player.calls, ["play 900"]);

        // Neither was stopped on, so one undo goes back to before both.
        deck.undo(&mut player);
        assert_eq!(deck.patch.cutoff, 2000.0);
        assert_eq!(player.calls.last().unwrap(), "restore 500 to 2000");
    }

    #[test]
    fn an_unrecorded_change_makes_no_step_and_undo_goes_back_past_it() {
        let (_root, mut deck) = deck();
        let mut player = Recorder::new(0);
        deck.record();
        deck.patch.cutoff = 700.0;
        deck.change_unrecorded(|patch| patch.cutoff = 500.0);
        deck.record();
        assert_eq!(deck.history.entries().len(), 2);
        assert_eq!(deck.patch.cutoff, 500.0);

        deck.undo(&mut player);
        assert_eq!(deck.patch.cutoff, 2000.0);
        assert_eq!(deck.history.entries().len(), 2);
    }

    #[test]
    fn init_is_played_and_sent_at_once_and_has_no_name() {
        let (_root, mut deck) = deck();
        let mut player = Recorder::new(0);
        deck.load(&mut player, "Bright");

        deck.init(&mut player, TestPatch::default());
        assert_eq!(deck.patch.cutoff, 2000.0);
        assert_eq!(deck.store.loaded_name(), "");
        assert_eq!(player.calls[1..], ["play 2000", "send 2000"]);
    }

    #[test]
    fn a_library_action_that_fails_says_so_until_one_works() {
        let (_root, mut deck) = deck();
        let path = |text| LibraryPath::parse(text).unwrap();
        deck.manage(Command::Duplicate(vec![path("Bright")]));
        assert_eq!(deck.store.last_error, None);

        let copy = Item::patch(path("Bright 2"));
        let rename = |name: &str| Command::Rename {
            item: copy.clone(),
            name: name.to_owned(),
        };
        deck.manage(rename("Bright"));
        let told = deck.store.last_error.clone().unwrap();
        assert!(told.starts_with("Could not rename "), "{told}");
        assert!(told.contains("Bright 2.test"), "{told}");

        deck.manage(rename("Dark"));
        assert_eq!(deck.store.last_error, None);
    }

    #[test]
    fn a_rename_ended_by_a_click_does_not_hide_that_the_patch_did_not_load() {
        let (_root, mut deck) = deck();
        let path = |text| LibraryPath::parse(text).unwrap();

        deck.act(
            &mut Recorder::new(0),
            vec![
                BrowserAction::Load {
                    patch: path("Missing"),
                    list: Vec::new(),
                },
                BrowserAction::Manage(Command::Rename {
                    item: Item::patch(path("Bright")),
                    name: "Dark".to_owned(),
                }),
            ],
        );

        let told = deck.store.last_error.clone().unwrap();
        assert!(told.contains("Missing"), "{told}");
        assert!(deck.store.resolve("Dark").is_ok());
    }

    #[test]
    fn undo_and_redo_hand_the_player_both_patches_and_keep_the_name() {
        let (_root, mut deck) = deck();
        let mut player = Recorder::new(0);
        deck.record();
        deck.patch.cutoff = 300.0;

        // The change since the last look is undone too.
        deck.undo(&mut player);
        assert_eq!(player.calls, ["restore 300 to 2000"]);
        deck.redo(&mut player);
        assert_eq!(deck.patch.cutoff, 300.0);
        assert_eq!(player.calls.last().unwrap(), "restore 2000 to 300");
        deck.redo(&mut player);
        assert_eq!(player.calls.len(), 2);
    }
}
