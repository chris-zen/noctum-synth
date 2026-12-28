//! [`Chimera`]: the instrument as the desktop app sees it.

use std::{collections::BTreeSet, path::Path};

use eframe::egui;

use synth_chimera::Program;
use synth_core::midi::clock::{MidiClockMode, MidiClockStatus};
use synth_desktop_core::{
    computer_keyboard::KeyboardNote,
    config::MidiSettings,
    host::{EngineStatus, HostState, InstrumentInfo, Tab},
    mcp::{buffers::Buffers, library::LibraryTools, op::McpOp},
    midi::InputChanges,
    patches::{bar::patch_bar, deck, history::Source},
    sequencer::{
        PatternKey, PatternView, SequencerPlaybackStatus, play_or_stop, sequencer_control_bar,
        sequencer_tab, take_keys, take_play_key,
    },
    settings::MidiState,
};

use crate::{
    config::{Config, INSTRUMENT},
    engine::{EngineBridge, Feedback},
    mcp::{
        RenderSnapshot,
        answer::{self, McpContext, Reply},
    },
    midi::{MidiInput, UiUpdate},
    output::{self, Control},
    patch_format::History,
    patch_player::{ChimeraPlayer, PatchDeck},
    patch_store,
    ui::{panel, sequencer::ChimeraSequencer, settings_view},
};

/// It has one, so all its patterns are of this one.
const LAYER: usize = 0;

/// Chimera on the UI thread. The app calls its methods in the order of a frame:
/// [`Self::take_keys`], [`Self::tick`], [`Self::finish_tick`], [`Self::undo`] or
/// [`Self::redo`], then the page of the tab.
pub struct Chimera {
    engine: EngineBridge,
    /// The same engine with the hardware on the MIDI output.
    control: Control,
    config: Config,
    /// The live patch with its library, history and browser.
    deck: PatchDeck,
    midi_input: MidiInput,
    pattern_view: PatternView,
    /// Keys of the pattern editor that wait for [`Self::apply_keys`].
    pattern_keys: Vec<PatternKey>,
    /// The key that plays and stops waits too.
    play_key: bool,
    /// What the sequencer last reported.
    playback: SequencerPlaybackStatus,
    /// What the engine last made of the MIDI clock.
    clock: Option<MidiClockStatus>,
    /// Patch files that the MCP tools wrote in this run.
    mcp_created_patches: BTreeSet<String>,
    /// Working copies of the MCP tools.
    mcp_buffers: Buffers<Program>,
}

impl Chimera {
    pub const INFO: InstrumentInfo = InstrumentInfo {
        name: "Chimera",
        folder: INSTRUMENT,
        sequencer: true,
        analysis_tabs: &[],
    };

    /// Opens the patches beside the settings file of `config`. Nothing is played
    /// before [`Self::start`] or [`Self::audio_started`].
    pub fn new(engine: EngineBridge, config: Config, host: &HostState) -> Self {
        let dir = config.path().parent().unwrap_or(Path::new(""));
        let deck = deck::PatchDeck::new(
            patch_store::open(dir, &config.unused()),
            History::load(dir),
            config.browser.clone(),
            Program::default(),
        );
        let control = Control {
            engine: engine.control.clone(),
            output: output::output(),
        };
        let midi_input = MidiInput::new(
            engine.control.clone(),
            control.output.clone(),
            config.cc_map.clone(),
        );
        midi_input.set_muted(host.synth_muted());
        Self {
            deck,
            midi_input,
            pattern_view: PatternView::default(),
            pattern_keys: Vec::new(),
            play_key: false,
            playback: SequencerPlaybackStatus::default(),
            clock: None,
            engine,
            control,
            config,
            mcp_created_patches: BTreeSet::new(),
            mcp_buffers: Buffers::default(),
        }
    }

    /// The folder with its files.
    pub fn folder(&self) -> &Path {
        self.config.path().parent().unwrap_or(Path::new(""))
    }

    /// What the app's MIDI inputs play Chimera with.
    pub fn midi_input(&self) -> MidiInput {
        self.midi_input.clone()
    }

    /// When the app starts and whenever Chimera is selected again: connects the MIDI
    /// output of the app's settings, and plays the patch as it was left, on the output
    /// too, with nothing held.
    pub fn start(&mut self, host: &HostState) {
        self.audio_started(host);
        self.control.follow(&self.deck.patch, host.master_volume);
        let output = host.desktop.midi.output(INSTRUMENT);
        self.control.output.lock().set_channel(output.channel);
        self.connect_midi_output(host);
    }

    /// Another instrument is selected: ends all that is held, on the MIDI output too,
    /// and closes that. No knob waits for a controller any more.
    pub fn leave(&mut self) {
        self.engine.control.panic();
        self.control.output.connect(None);
        self.midi_input.learn(None);
        self.clock = None;
        self.playback = SequencerPlaybackStatus::default();
    }

    /// Brings the engine of a new audio session to the live patch, the volume and the
    /// clock mode of the app. The hardware on the MIDI output plays on as it is.
    pub fn audio_started(&mut self, host: &HostState) {
        let engine = &self.engine.control;
        engine.panic();
        engine.play_program(&self.deck.patch);
        self.playback = SequencerPlaybackStatus::default();
        self.control
            .set_midi_clock_mode(host.desktop.midi.clock_mode);
        self.mute_changed(host);
    }

    /// Plays a note of the computer keyboard, here and on the MIDI output.
    pub fn note(&self, note: KeyboardNote) {
        match note {
            KeyboardNote::On { note, velocity } => self.control.note_on(note, velocity),
            KeyboardNote::Off { note } => self.control.note_off(note),
        }
    }

    /// Lets go of all that is held and cuts off all that sounds, echoes and reverb
    /// too. The hardware on the MIDI output does the same.
    pub fn stop_all(&self) {
        self.control.stop_all();
    }

    /// Lets go of what the MIDI inputs hold if one of them went, or listens to
    /// another channel now. Which one holds what is known for the MIDI output only, so
    /// here all of it goes.
    pub fn midi_inputs_changed(&self, changes: &InputChanges) {
        for &cut_off in &changes.cut_off {
            self.control.output.release_input(cut_off);
        }
        if changes.closed || changes.other_channel {
            self.engine.control.let_go();
        }
    }

    /// Takes the master volume that the user just set, and sends it to the MIDI
    /// output. While muted it changes nothing that sounds.
    pub fn master_volume_changed(&self, host: &HostState) {
        if host.synth_muted() {
            self.engine.control.set_master_volume(0.0);
        } else {
            self.control.set_master_volume(host.master_volume);
        }
    }

    /// Falls silent or plays again, after the user chose what to hear. The MIDI
    /// output is not told.
    pub fn mute_changed(&self, host: &HostState) {
        let muted = host.synth_muted();
        self.midi_input.set_muted(muted);
        let volume = if muted { 0.0 } else { host.master_volume };
        self.engine.control.set_master_volume(volume);
    }

    pub fn status(&self) -> EngineStatus {
        EngineStatus {
            active_voices: self.engine.active_voices(),
            total_voices: synth_chimera::VOICES,
            sequencing: self.playback.running || self.playback.recording,
        }
    }

    /// Takes the keys that have a use on `host.tab` from the input of the main window,
    /// before anything else reads them. `typing` is whether a text field has the keyboard.
    pub fn take_keys(
        &mut self,
        ctx: &egui::Context,
        input: &mut egui::RawInput,
        typing: bool,
        host: &HostState,
    ) {
        if host.tab == Tab::Sound {
            self.deck.take_keys(ctx, input, typing);
        }
        if typing {
            return;
        }
        let on_sequencer = host.tab == Tab::Sequencer;
        if on_sequencer {
            self.pattern_keys = take_keys(input);
        }
        // Elsewhere only if there is something to play.
        if on_sequencer || self.deck.patch.patterns.has_rows() {
            self.play_key = take_play_key(input);
        }
    }

    /// Does what the keys of [`Self::take_keys`] are for, so that this frame already
    /// shows it.
    pub fn apply_keys(&mut self, ctx: &egui::Context, host: &HostState) {
        let view = &mut self.pattern_view;
        let mut sequencer = sequencer(
            &mut self.deck,
            &self.control,
            self.playback,
            self.clock,
            host,
        );
        for key in std::mem::take(&mut self.pattern_keys) {
            if let Some(text) = view.handle_key(key, &mut sequencer, LAYER) {
                ctx.copy_text(text);
            }
        }
        if std::mem::take(&mut self.play_key) {
            play_or_stop(&mut sequencer, LAYER);
        }
    }

    /// Once a frame, before anything is drawn: takes what the engine and MIDI
    /// report, and then the history looks at the patch.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        for message in self.engine.take_feedback() {
            match message {
                Feedback::Clock(clock) => self.clock = Some(clock),
                Feedback::Playback(playback) => self.playback = playback,
                Feedback::RecordedKey(key) => {
                    let mut sequencer = sequencer(
                        &mut self.deck,
                        &self.control,
                        self.playback,
                        self.clock,
                        host,
                    );
                    self.pattern_view.record_key(&mut sequencer, LAYER, key);
                }
                Feedback::UsedPatterns(patterns) => drop(patterns),
            }
        }
        let mut map_changed = false;
        for update in self.midi_input.take_updates() {
            match update {
                UiUpdate::Param(id, value) => self.deck.patch.set_param(id, value),
                UiUpdate::MasterVolume(volume) => host.master_volume = volume,
                UiUpdate::MapChanged => map_changed = true,
            }
        }
        if map_changed {
            self.save_config();
        }
        // A knob that is out of view would take the next controller that moves.
        if host.tab != Tab::Sound {
            self.midi_input.learn(None);
        }
        if !self.pattern_view.is_drawing(ctx) {
            let change = self.pattern_view.take_change();
            self.deck.record_labelled(change.as_deref());
        }
    }

    /// Answers a tool of the app's MCP server, between [`Self::tick`] and
    /// [`Self::finish_tick`]. The history learns which tool made a change.
    pub fn mcp(&mut self, host: &mut HostState, op: McpOp) -> Result<Reply, String> {
        let tool = op.tool();
        let label = op.label().map(str::to_owned);
        self.with_tools(host, tool, label.as_deref(), |ctx| answer::answer(ctx, op))
    }

    /// Makes the sound of a comparison the live one.
    pub fn apply_attempt(&mut self, host: &mut HostState, attempt: &RenderSnapshot) -> Reply {
        self.with_tools(host, "apply_attempt", None, |ctx| {
            Reply::Json(answer::apply_program(ctx, attempt.program.clone()))
        })
    }

    fn with_tools<T>(
        &mut self,
        host: &mut HostState,
        tool: &str,
        label: Option<&str>,
        run: impl FnOnce(&mut McpContext<'_>) -> T,
    ) -> T {
        let mut library_changes = Vec::new();
        let answer = run(&mut McpContext {
            program: &mut self.deck.patch,
            library: LibraryTools {
                store: &mut self.deck.store,
                created: &mut self.mcp_created_patches,
                changes: &mut library_changes,
                allow_overwrite: host.desktop.mcp.allow_overwrite_patches,
            },
            control: &self.control,
            muted: host.synth_muted(),
            master_volume: &mut host.master_volume,
            sample_rate: host.audio.sample_rate,
            buffers: &mut self.mcp_buffers,
        });
        self.deck.history.observe_labelled(
            &self.deck.patch,
            self.deck.store.loaded_name(),
            Source::Ai(tool.to_owned()),
            label,
        );
        self.deck.library_changed(&library_changes);
        answer
    }

    /// Does what waits, such as the end of a preview note, and connects the MIDI
    /// output again if its device is back.
    pub fn finish_tick(&mut self, ctx: &egui::Context, host: &HostState) {
        let (deck, mut player) = self.player(host);
        deck.tick(ctx, &mut player);
        self.control.follow(&self.deck.patch, host.master_volume);
        self.control.output.tick();
    }

    pub fn undo(&mut self, host: &HostState) {
        let (deck, mut player) = self.player(host);
        deck.undo(&mut player);
    }

    pub fn redo(&mut self, host: &HostState) {
        let (deck, mut player) = self.player(host);
        deck.redo(&mut player);
    }

    pub fn sound_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        // Another instrument's page has lists and bars of the same names.
        ui.push_id(INSTRUMENT, |ui| {
            let (deck, mut player) = self.player(host);
            patch_bar(ui, deck, &mut player, Program::default, |_, _, _| None);
            deck.show_dialogs(ui.ctx());
            ui.add_space(8.0);
            let followed_bpm = followed_bpm(self.clock, host);
            let mut sequencer = sequencer(
                &mut self.deck,
                &self.control,
                self.playback,
                self.clock,
                host,
            );
            sequencer_control_bar(ui, &mut self.pattern_view, &mut sequencer, LAYER);
            ui.add_space(8.0);
            let (control, patch) = (&self.control, &mut self.deck.patch.patch);
            panel::show(ui, patch, control, &self.midi_input, followed_bpm);
        });
    }

    pub fn sequencer_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        ui.push_id(INSTRUMENT, |ui| {
            let mut sequencer = sequencer(
                &mut self.deck,
                &self.control,
                self.playback,
                self.clock,
                host,
            );
            sequencer_tab(ui, &mut self.pattern_view, &mut sequencer, LAYER);
        });
    }

    /// Chimera's part of the Settings page.
    pub fn settings_tab(&mut self, ui: &mut egui::Ui) {
        if settings_view::show(ui) {
            self.midi_input.reset_map();
            self.save_config();
        }
    }

    pub fn midi_state(&self) -> MidiState {
        let output = &self.control.output;
        output.refresh_available_ports();
        MidiState {
            output: Some(output.connection_state()),
            clock: self.clock,
            // No message tells it to follow a clock.
            output_clock: false,
            channels_set_by: None,
        }
    }

    /// Connects the MIDI output of the app's settings, or none.
    pub fn connect_midi_output(&self, host: &HostState) {
        let output = host.desktop.midi.output(INSTRUMENT);
        self.control.output.connect(output.port.as_deref());
    }

    /// Follows the clock and the output's channel after the page changed the MIDI
    /// settings from `previous`.
    pub fn follow_midi_settings(&self, host: &HostState, previous: &MidiSettings) {
        let control = &self.control;
        let midi = &host.desktop.midi;
        let channel = midi.output(INSTRUMENT).channel;
        if channel != previous.output(INSTRUMENT).channel {
            control.output.lock().set_channel(channel);
        }
        if midi.clock_mode != previous.clock_mode {
            control.set_midi_clock_mode(midi.clock_mode);
        } else if midi.clock_source != previous.clock_source && midi.clock_mode.receives_clock() {
            // What was learned from the other source ends.
            control.set_midi_clock_mode(MidiClockMode::Off);
            control.set_midi_clock_mode(midi.clock_mode);
        }
    }

    /// Writes what changed of the settings, the live patch and the history.
    pub fn save(&mut self) {
        self.save_config();
        self.deck.persist();
    }

    /// Before the last [`Self::save`]: stops on the patch that is being browsed, and
    /// lets go of the MIDI output.
    pub fn close(&mut self) {
        self.deck.keep_browsed();
        self.deck.history.settle();
        self.deck.record();
        self.control.output.connect(None);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn patch(&self) -> synth_chimera::Patch {
        self.deck.patch.patch
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn program(&self) -> &Program {
        &self.deck.patch
    }

    /// Has this in place of the live program, as if the user had made it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_patch(&mut self, program: impl Into<Program>) {
        self.deck.patch = program.into();
        self.control.play_program(&self.deck.patch);
    }

    fn save_config(&mut self) {
        self.config.cc_map = self.midi_input.map();
        self.config.browser = self.deck.browser_settings().clone();
        self.config.save();
    }

    /// The deck, and what plays its patches.
    fn player(&mut self, host: &HostState) -> (&mut PatchDeck, ChimeraPlayer<'_>) {
        let player = ChimeraPlayer::new(&self.control, &self.deck.patch, host.synth_muted());
        (&mut self.deck, player)
    }
}

/// The live patterns, and what plays them.
fn sequencer<'a>(
    deck: &'a mut PatchDeck,
    control: &'a Control,
    playback: SequencerPlaybackStatus,
    clock: Option<MidiClockStatus>,
    host: &HostState,
) -> ChimeraSequencer<'a> {
    ChimeraSequencer {
        program: &mut deck.patch,
        control,
        playback,
        followed_bpm: followed_bpm(clock, host),
    }
}

/// The learnt tempo while the app follows a MIDI clock.
fn followed_bpm(clock: Option<MidiClockStatus>, host: &HostState) -> Option<f32> {
    clock
        .filter(|_| host.desktop.midi.clock_mode.receives_clock())
        .and_then(|clock| clock.learned_bpm)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use eframe::egui;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use synth_chimera::{
        ModDestination, ModSlot, ModSource, ParamId, Patch, PatchFile, ResonatorEngine,
    };
    use synth_core::midi::clock::MidiClockMode;
    use synth_core::sequencer::KeyEvent;
    use synth_desktop_core::{
        config::{DesktopSettings, SettingsFile},
        host::{HostState, Tab},
        mcp::op::McpOp,
        midi::{
            InputChanges, InputContext, MidiInputEntry, MidiInputFlags, Player,
            SharedMidiClockMode,
            offline::{OfflinePorts, PortEvent},
        },
        render::Monitor,
    };

    use crate::{
        config::{self, INSTRUMENT},
        engine::{EngineAudio, EngineBridge, Feedback},
        instrument::Chimera,
        test_engine::{TestEngine, take_commands, test_engine, with_note},
    };

    #[test]
    fn a_new_engine_gets_the_whole_sound() {
        let mut fixture = Fixture::new();
        fixture.host.master_volume = 0.0;
        fixture.host.desktop.midi.clock_mode = MidiClockMode::Slave;
        let mut patch = Patch::default();
        for id in ParamId::ALL {
            let spec = id.spec();
            patch.set_param(id, 0.5 * (spec.min + spec.max));
        }
        patch.arp.enabled = false;
        fixture.chimera.deck.patch = patch.into();
        fixture.chimera.audio_started(&fixture.host);

        assert_eq!(fixture.engine.midi_clock_mode(), MidiClockMode::Off);
        fixture.play();
        assert_eq!(fixture.engine.patch(), &patch);
        assert_eq!(fixture.engine.midi_clock_mode(), MidiClockMode::Slave);
        fixture.engine.note_on(48, 1.0);
        assert_eq!(fixture.play(), 0.0);
    }

    #[test]
    fn silence_and_the_volume_reach_the_engine() {
        let mut fixture = Fixture::new();
        fixture.chimera.start(&fixture.host);
        fixture.play();
        fixture.host.monitor = Monitor::Off;
        fixture.chimera.mute_changed(&fixture.host);
        fixture.chimera.engine.control.note_on(48, 1.0);
        fixture.play();
        assert_eq!(fixture.play(), 0.0);

        // Neither the slider nor a controller plays while it is silent.
        fixture.chimera.master_volume_changed(&fixture.host);
        fixture.hears(&[0xb0, 7, 127]);
        fixture.chimera.engine.control.note_on(48, 1.0);
        assert_eq!(fixture.play(), 0.0);

        fixture.host.monitor = Monitor::Synth;
        fixture.chimera.mute_changed(&fixture.host);
        fixture.chimera.engine.control.note_on(48, 1.0);
        fixture.play();
        assert!(fixture.play() > 0.01);
        fixture.hears(&[0xb0, 7, 0]);
        fixture.tick();
        assert_eq!(fixture.host.master_volume, 0.0);
    }

    #[test]
    fn the_hardware_is_told_by_tools_and_the_volume_until_chimera_is_left() {
        let ports = OfflinePorts::install();
        ports.plug("Micro");
        let mut fixture = Fixture::new();
        let output = fixture.host.desktop.midi.output_mut(INSTRUMENT);
        output.port = Some("Micro".to_owned());
        fixture.chimera.start(&fixture.host);
        ports.take_events();
        let last_sent = || match ports.take_events().pop() {
            Some(PortEvent::Sent(_, message)) => Some(message),
            _ => None,
        };

        fixture.set(json!({ "exciter_colour": 1.0 }));
        assert!(
            ports
                .take_events()
                .contains(&PortEvent::Sent("Micro".to_owned(), vec![0xb0, 70, 127]))
        );
        fixture.host.master_volume = 0.0;
        fixture.chimera.master_volume_changed(&fixture.host);
        assert_eq!(last_sent(), Some(vec![0xb0, 7, 0]));
        // What is heard here is no matter of the hardware's.
        fixture.host.monitor = Monitor::External;
        fixture.chimera.mute_changed(&fixture.host);
        fixture.host.master_volume = 1.0;
        fixture.chimera.master_volume_changed(&fixture.host);
        assert_eq!(last_sent(), None);

        fixture.chimera.leave();
        assert!(!ports.has_open_outputs());
        fixture.set(json!({ "exciter_colour": 0.0 }));
        assert_eq!(last_sent(), None);
        fixture.chimera.start(&fixture.host);
        let sent = ports.take_events();
        let is_sent =
            |message: &[u8]| sent.contains(&PortEvent::Sent("Micro".to_owned(), message.to_vec()));
        assert!(is_sent(&[0xb0, 70, 0]) && is_sent(&[0xb0, 7, 127]));
    }

    #[test]
    fn stop_all_and_an_input_that_goes_let_go_of_everything() {
        let releases: [fn(&Chimera); 3] = [
            Chimera::stop_all,
            |chimera| {
                chimera.midi_inputs_changed(&InputChanges {
                    closed: true,
                    ..InputChanges::default()
                });
            },
            |chimera| {
                chimera.midi_inputs_changed(&InputChanges {
                    other_channel: true,
                    ..InputChanges::default()
                });
            },
        ];
        for release in releases {
            let mut fixture = Fixture::new();
            // The wheel and the aftertouch each silence it.
            let patch = &mut fixture.chimera.deck.patch;
            for (slot, source) in [ModSource::ModWheel, ModSource::Aftertouch]
                .into_iter()
                .enumerate()
            {
                patch.modulation[slot] = ModSlot {
                    enabled: true,
                    source,
                    destination: ModDestination::Level,
                    amount: -1.0,
                };
            }
            patch.exciter.contour = 1.0;
            fixture.chimera.start(&fixture.host);
            // The key goes up, and the pedal holds its note.
            for message in [
                [0xb0, 64, 127],
                [0xe0, 0, 0],
                [0x90, 48, 127],
                [0x80, 48, 0],
            ] {
                fixture.hears(&message);
            }
            fixture
                .chimera
                .midi_inputs_changed(&InputChanges::default());
            for _ in 0..8 {
                fixture.play();
            }
            assert!(fixture.play() > 0.01);
            fixture.hears(&[0xb0, 1, 127]);
            fixture.hears(&[0xd0, 127]);
            fixture.play();
            assert!(fixture.play() < 0.001);

            release(&fixture.chimera);
            for _ in 0..20 {
                fixture.play();
            }
            assert!(!fixture.engine.is_sounding());
            fixture.hears(&[0x90, 48, 127]);
            assert!(fixture.play() > 0.01);
        }
    }

    #[test]
    fn a_controller_moves_the_patch_and_what_it_learnt_is_saved() {
        let mut fixture = Fixture::new();
        fixture.chimera.midi_input.learn(Some(ParamId::TubeReed));
        fixture.hears(&[0xb0, 21, 127]);
        fixture.tick();
        assert_eq!(fixture.chimera.deck.patch.param(ParamId::TubeReed), 1.0);
        assert_eq!(fixture.saved()["cc_map"]["tube_reed"], 21);

        fixture.reopen();
        fixture.hears(&[0xb0, 21, 0]);
        fixture.tick();
        assert_eq!(fixture.chimera.deck.patch.param(ParamId::TubeReed), -1.0);
    }

    #[test]
    fn the_space_bar_plays_a_pattern_and_editor_keys_change_it() {
        let mut fixture = Fixture::new();
        fixture.chimera.set_patch(with_note(48, 0));
        fixture.tick();
        fixture.press(egui::Key::Space);
        fixture.play();
        assert!(fixture.engine.sequencer_running());

        fixture.host.tab = Tab::Sequencer;
        fixture.press(egui::Key::Enter);
        fixture.play();
        let patterns = fixture.chimera.deck.patch.patterns.clone();
        assert!(!patterns.selected().rows[0].note_steps()[0].on);
        assert_eq!(fixture.engine.patterns(), Some(&patterns));
        assert!(fixture.engine.sequencer_running());
        fixture.tick();
        fixture.chimera.undo(&fixture.host);
        assert_eq!(fixture.chimera.deck.patch, with_note(48, 0));
        fixture.play();
        assert!(fixture.engine.sequencer_running());

        fixture.chimera.stop_all();
        fixture.play();
        assert!(!fixture.engine.sequencer_running());
    }

    /// With no patterns the key stays free for a focused button.
    #[test]
    fn the_space_bar_does_nothing_on_the_sound_tab_without_a_pattern() {
        let mut fixture = Fixture::new();
        fixture.chimera.start(&fixture.host);
        fixture.press(egui::Key::Space);
        fixture.play();
        assert!(!fixture.engine.sequencer_running());
    }

    #[test]
    fn a_recorded_key_is_written_into_the_pattern_and_saved() {
        let mut fixture = Fixture::new();
        fixture.chimera.start(&fixture.host);
        fixture.play();
        let press = KeyEvent::Press {
            note: 50,
            velocity: 90,
            place: None,
        };
        // A key goes into a stopped pattern once it is let go.
        for key in [press, KeyEvent::Release { note: 50, tick: 0 }] {
            let feedback = &mut fixture.audio.feedback;
            feedback.push(Feedback::RecordedKey(key)).unwrap();
        }
        fixture.tick();
        let written = fixture.chimera.deck.patch.clone();
        assert_eq!(written.patterns.selected().rows.len(), 1);
        fixture.play();
        assert_eq!(fixture.engine.patterns(), Some(&written.patterns));
        fixture.chimera.close();
        fixture.chimera.save();
        fixture.reopen();
        assert_eq!(fixture.chimera.deck.patch, written);
    }

    #[test]
    fn a_knob_that_is_out_of_view_does_not_learn() {
        let mut fixture = Fixture::new();
        fixture.chimera.midi_input.learn(Some(ParamId::TubeReed));
        fixture.tick();
        assert!(fixture.chimera.midi_input.learning().is_some());
        fixture.host.tab = Tab::Settings;
        fixture.tick();
        assert_eq!(fixture.chimera.midi_input.learning(), None);
    }

    #[test]
    fn the_followed_clock_starts_anew_from_another_source() {
        let mut fixture = Fixture::new();
        fixture.host.desktop.midi.clock_mode = MidiClockMode::Slave;
        fixture.chimera.start(&fixture.host);
        for tick in 0..6 {
            let mut receiver = fixture.chimera.midi_input().receiver();
            context(true).deliver(&mut receiver, tick * 20_000, &[0xf8]);
        }
        fixture.play();
        assert_eq!(fixture.engine.tempo_bpm(), 125.0);

        let previous = fixture.host.desktop.midi.clone();
        fixture.host.desktop.midi.clock_source = Some("Other".to_owned());
        fixture
            .chimera
            .follow_midi_settings(&fixture.host, &previous);
        fixture.play();
        let bpm = fixture.chimera.deck.patch.clock.bpm;
        assert_eq!(fixture.engine.tempo_bpm(), bpm);
    }

    #[test]
    fn the_patch_its_history_and_the_browser_come_back() {
        let mut fixture = Fixture::new();
        fixture.tick();
        let before = fixture.chimera.deck.patch.clone();
        fixture.chimera.deck.patch.resonator.damping = 0.9;
        let after = fixture.chimera.deck.patch.clone();
        fixture.chimera.close();
        fixture.chimera.save();

        fixture.reopen();
        assert_eq!(fixture.chimera.deck.patch, after);
        fixture.chimera.undo(&fixture.host);
        assert_eq!(fixture.chimera.deck.patch, before);
        fixture.chimera.redo(&fixture.host);
        assert_eq!(fixture.chimera.deck.patch, after);
    }

    /// The file of the last build that was an app of its own, each entry changed.
    #[test]
    fn an_older_build_starts_with_its_file_as_it_left_it() {
        let mut patch = Patch::default();
        patch.set_param(ParamId::ResonatorDamping, 0.9);
        let older = json!({
            "midi_inputs": [{ "port": "Keys", "control": true, "patches": true, "forward": false, "channel": 3 }],
            "clock_mode": "Slave",
            "clock_source": "Keys",
            "cc_map": { "body_damping": 21, "exciter_shape": 71 },
            "patch": PatchFile::from(&patch),
            "master_volume": 0.25,
            "loaded_patch": "Factory/Bass/Round Bass",
            "browser": { "height": 300.0, "a_later_entry": 1 },
            "mcp": { "enabled": true, "port": 7412, "token": "not one" },
            "main_viewport": { "position": [10.0, 20.0], "size": [768.0, 500.0] },
            "scope_open": true,
            "scope": { "fft_size": 4096 },
            "computer_keyboard": true,
        });
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &older);
        let mut fixture = Fixture::open(dir);
        assert_eq!(fixture.chimera.deck.patch.patch, patch);
        let loaded = fixture.chimera.deck.store.loaded_name();
        assert_eq!(loaded, "Factory/Bass/Round Bass");
        assert!(fixture.chimera.deck.store.is_modified(&patch.into()));
        // The app's own settings win: nothing of these gets into them.
        let host = &fixture.host;
        assert_eq!(host.master_volume, DesktopSettings::default().master_volume);
        assert!(!host.desktop.mcp.enabled && host.desktop.midi.inputs.is_empty());

        fixture.chimera.deck.patch.resonator.damping = 0.1;
        fixture.chimera.close();
        fixture.chimera.save();
        let mut expected = older;
        expected["cc_map"]["resonator_damping"] = json!(21);
        let mut saved = fixture.saved();
        for entries in [&mut saved, &mut expected] {
            // It gained its defaults.
            let browser = entries["browser"].as_object_mut().unwrap();
            browser.retain(|name, _| name == "height" || name == "a_later_entry");
        }
        assert_eq!(saved, expected);

        // The old name of a knob does not bring back a controller it gave up.
        fixture
            .chimera
            .midi_input
            .learn(Some(ParamId::ExciterColour));
        fixture.hears(&[0xb0, 21, 0]);
        fixture.tick();
        fixture.reopen();
        let map = fixture.chimera.midi_input.map();
        assert_eq!(map.controller(ParamId::ResonatorDamping), None);
        assert_eq!(map.controller(ParamId::ExciterColour), Some(21));
    }

    #[test]
    fn what_a_tool_sets_reaches_the_panel_the_engine_and_the_history() {
        let mut fixture = Fixture::new();
        fixture.chimera.start(&fixture.host);
        fixture.play();
        fixture.set(json!({ "resonator_engine": "modal", "bpm": 90 }));
        fixture.play();
        let patch = fixture.chimera.deck.patch.clone();
        assert_eq!(patch.resonator.engine, ResonatorEngine::Modal);
        assert_eq!(fixture.engine.patch(), &patch.patch);

        // So many go as one patch, which the queue always has room for.
        let all = ParamId::ALL.into_iter().map(|id| id.spec());
        let all = all.map(|spec| (spec.key.to_owned(), json!(spec.min)));
        fixture.set(Value::Object(all.collect()));
        let sent = fixture.audio.commands.slots();
        assert_eq!(sent, 1);
        fixture.play();
        assert_eq!(fixture.engine.patch(), &fixture.chimera.deck.patch.patch);
        fixture.chimera.undo(&fixture.host);
        assert_eq!(fixture.chimera.deck.patch, patch);
    }

    #[test]
    fn a_tool_sets_a_switch_with_booleans_and_their_names() {
        let mut fixture = Fixture::new();
        for (value, on) in [
            (json!(true), true),
            (json!(false), false),
            (json!("On"), true),
            (json!("off"), false),
            (json!(1), true),
        ] {
            fixture.set(json!({ "play_legato": value }));
            assert_eq!(fixture.chimera.deck.patch.play.legato, on, "{value}");
        }
        for wrong in [
            json!({ "play_legato": "Modal" }),
            json!({ "resonator_damping": true }),
            json!({ "resonator_engine": "Saw" }),
        ] {
            assert!(fixture.try_set(wrong.clone()).is_err(), "{wrong}");
        }
    }

    struct Fixture {
        dir: TempDir,
        ctx: egui::Context,
        host: HostState,
        chimera: Chimera,
        audio: EngineAudio,
        engine: TestEngine,
    }

    impl Fixture {
        fn new() -> Self {
            Self::open(tempfile::tempdir().unwrap())
        }

        fn open(dir: TempDir) -> Self {
            let desktop = SettingsFile::new(dir.path().join("desktop.json"), Default::default());
            let host = HostState::new(desktop);
            let bridge = EngineBridge::new();
            let audio = bridge.rebind();
            let config = config::load(dir.path()).unwrap();
            Self {
                chimera: Chimera::new(bridge, config, &host),
                ctx: egui::Context::default(),
                dir,
                host,
                audio,
                engine: test_engine(),
            }
        }

        fn tick(&mut self) {
            self.chimera.tick(&self.ctx, &mut self.host);
        }

        fn reopen(&mut self) {
            let dir = std::mem::replace(&mut self.dir, tempfile::tempdir().unwrap());
            *self = Self::open(dir);
        }

        /// As the tool `set_params` does.
        fn set(&mut self, params: Value) {
            self.try_set(params).unwrap();
        }

        fn try_set(&mut self, params: Value) -> Result<(), String> {
            let op = McpOp::SetParams {
                params: params.as_object().unwrap().clone(),
                layer: None,
            };
            self.chimera.mcp(&mut self.host, op).map(drop)
        }

        fn hears(&self, message: &[u8]) {
            let mut receiver = self.chimera.midi_input().receiver();
            context(false).deliver(&mut receiver, 0, message);
        }

        /// As the app does with a key on the main window.
        fn press(&mut self, key: egui::Key) {
            let mut input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..egui::RawInput::default()
            };
            let chimera = &mut self.chimera;
            chimera.take_keys(&self.ctx, &mut input, false, &self.host);
            chimera.apply_keys(&self.ctx, &self.host);
        }

        /// The loudest sample of the next quarter of a second.
        fn play(&mut self) -> f32 {
            self.chimera.finish_tick(&self.ctx, &self.host);
            take_commands(&mut self.audio, &mut self.engine);
            let mut output = vec![0.0; 12_000];
            self.engine.process_interleaved(&mut output, 1);
            output
                .iter()
                .fold(0.0, |peak, sample| peak.max(sample.abs()))
        }

        fn saved(&self) -> Value {
            let path = self.dir.path().join("chimera/config.json");
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
        }
    }

    fn write(root: &Path, config: &Value) {
        fs::create_dir_all(root.join("chimera")).unwrap();
        fs::write(root.join("chimera/config.json"), config.to_string()).unwrap();
    }

    fn context(is_clock_source: bool) -> InputContext {
        InputContext {
            port: "Keys".to_owned(),
            player: Player::input(0),
            flags: MidiInputFlags::from_entry(&MidiInputEntry::new("Keys"), is_clock_source),
            clock_mode: SharedMidiClockMode::new(MidiClockMode::Slave),
        }
    }
}
