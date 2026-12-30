//! [`Talos`]: the instrument as the desktop app sees it.

use std::{collections::BTreeSet, path::Path};

use eframe::egui;

use noctum_core::midi::clock::{MidiClockMode, MidiClockStatus};
use noctum_desktop_core::{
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
use noctum_talos::{Program, VOICES, midi::PatternChange};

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
    patch_player::{PatchDeck, TalosPlayer},
    patch_store,
    ui::{panel, sequencer::TalosSequencer, settings_view},
};

/// Talos on the UI thread. The app calls its methods in the order of a frame:
/// [`Self::take_keys`], [`Self::tick`], [`Self::finish_tick`], [`Self::undo`] or
/// [`Self::redo`], then the page of the tab.
pub struct Talos {
    engine: EngineBridge,
    /// The same engine with the hardware on the MIDI output.
    control: Control,
    config: Config,
    /// The live program with its library, history and browser.
    deck: PatchDeck,
    midi_input: MidiInput,
    /// The voice whose drum the Sound page shows.
    selected_voice: usize,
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

impl Talos {
    pub const INFO: InstrumentInfo = InstrumentInfo {
        name: "Talos",
        folder: INSTRUMENT,
        sequencer: true,
        pads: VOICES,
        analysis_tabs: &[],
    };

    /// Opens the programs beside the settings file of `config`. Nothing is played
    /// before [`Self::start`] or [`Self::audio_started`].
    pub fn new(engine: EngineBridge, config: Config, host: &HostState) -> Self {
        let dir = config.path().parent().unwrap_or(Path::new(""));
        let deck = deck::PatchDeck::new(
            patch_store::open(dir),
            History::load(dir),
            config.browser.clone(),
            Program::default(),
        );
        let control = Control {
            engine: engine.control.clone(),
            output: output::output(),
        };
        control.set_param_send(config.param_send);
        let midi_input = MidiInput::new(
            engine.control.clone(),
            control.output.clone(),
            config.cc_map.clone(),
        );
        midi_input.set_muted(host.synth_muted());
        midi_input.set_pattern_change(pattern_change(config.patterns_change_now));
        Self {
            deck,
            midi_input,
            selected_voice: 0,
            pattern_view: PatternView::for_drums(),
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

    /// What the app's MIDI inputs play Talos with.
    pub fn midi_input(&self) -> MidiInput {
        self.midi_input.clone()
    }

    /// When the app starts and whenever Talos is selected again: connects the MIDI
    /// output of the app's settings, and plays the program as it was left, on the output
    /// too, with nothing held.
    pub fn start(&mut self, host: &HostState) {
        self.deck
            .store
            .set_factory_editable(host.desktop.edit_factory_patches);
        self.audio_started(host);
        self.control
            .follow(&self.deck.patch.kit, host.master_volume);
        let output = host.desktop.midi.output(INSTRUMENT);
        self.control.output.lock().set_channel(output.channel);
        self.connect_midi_output(host);
    }

    /// Another instrument is selected: ends all that sounds, on the MIDI output too, and
    /// closes that. No knob waits for a controller any more.
    pub fn leave(&mut self) {
        self.engine.control.panic();
        self.control.output.connect(None);
        self.midi_input.learn(None);
        self.clock = None;
        self.playback = SequencerPlaybackStatus::default();
    }

    /// Brings the engine of a new audio session to the live program, the volume and the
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

    /// Plays a pad of the computer keyboard, here and on the MIDI output.
    pub fn note(&self, note: KeyboardNote) {
        match note {
            KeyboardNote::On { note, velocity } => {
                self.control
                    .press(&self.deck.patch.kit, note.into(), velocity);
            }
            KeyboardNote::Off { note } => self.control.release(note.into()),
        }
    }

    /// Stops the pattern and cuts off all that sounds, echoes and reverb too. The
    /// hardware on the MIDI output does the same.
    pub fn stop_all(&self) {
        self.control.stop_all();
    }

    /// Lets go on the MIDI output of what an input that went held there. Drums need no
    /// end.
    pub fn midi_inputs_changed(&self, changes: &InputChanges) {
        for &cut_off in &changes.cut_off {
            self.control.output.release_input(cut_off);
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
            total_voices: VOICES,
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
        if host.tab == Tab::Sequencer {
            self.pattern_keys = take_keys(input);
        }
        self.play_key = take_play_key(input);
    }

    /// Does what the keys of [`Self::take_keys`] are for, so that this frame already
    /// shows it.
    pub fn apply_keys(&mut self, ctx: &egui::Context, host: &HostState) {
        let keys = std::mem::take(&mut self.pattern_keys);
        let play = std::mem::take(&mut self.play_key);
        let (view, mut sequencer) = self.sequencer(host);
        for key in keys {
            if let Some(text) = view.handle_key(key, &mut sequencer, 0) {
                ctx.copy_text(text);
            }
        }
        if play {
            play_or_stop(&mut sequencer, 0);
        }
    }

    /// Once a frame, before anything is drawn: takes what the engine and MIDI
    /// report, and then the history looks at the program.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        self.deck
            .store
            .set_factory_editable(host.desktop.edit_factory_patches);
        for message in self.engine.take_feedback() {
            match message {
                Feedback::Clock(clock) => self.clock = Some(clock),
                Feedback::Playback(playback) => self.playback = playback,
                Feedback::RecordedKey(key) => {
                    let (view, mut sequencer) = self.sequencer(host);
                    view.record_key(&mut sequencer, 0, key);
                }
                Feedback::UsedPatterns(patterns) => drop(patterns),
            }
        }
        let mut map_changed = false;
        for update in self.midi_input.take_updates() {
            match update {
                UiUpdate::Param(id, value) => self.deck.patch.kit.set_param(id, value),
                UiUpdate::MasterVolume(volume) => host.master_volume = volume,
                UiUpdate::MapChanged => map_changed = true,
                UiUpdate::Pattern(edit) => self.deck.change_unrecorded(|program| {
                    program.patterns.apply(edit);
                }),
                UiUpdate::Program(number) => self.load_numbered(number, host),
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

    /// Plays the program that a Program Change asks for. The MIDI output is not told.
    fn load_numbered(&mut self, number: usize, host: &HostState) {
        self.deck.store.refresh();
        let numbered = patch_store::numbered(&self.deck.store);
        let Some(path) = numbered.get(number) else {
            return;
        };
        let program = match self.deck.store.load_patch(path.as_str()) {
            Ok(program) => program,
            Err(error) => {
                self.deck.store.last_error = Some(error);
                return;
            }
        };
        self.control.engine.play_program(&program);
        let (deck, mut player) = self.player(host);
        deck.show_playing(&mut player, |_, live, store| {
            *live = program;
            store.set_loaded_patch(path.as_str(), live);
        });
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
        self.control
            .follow(&self.deck.patch.kit, host.master_volume);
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
            let (view, mut sequencer) = self.sequencer(host);
            sequencer_control_bar(ui, view, &mut sequencer, 0);
            ui.add_space(8.0);
            let kit = &mut self.deck.patch.kit;
            let voice = &mut self.selected_voice;
            panel::show(ui, kit, voice, &self.control, &self.midi_input);
        });
    }

    pub fn sequencer_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        ui.push_id(INSTRUMENT, |ui| {
            let (view, mut sequencer) = self.sequencer(host);
            sequencer_tab(ui, view, &mut sequencer, 0);
        });
    }

    /// Talos's part of the Settings page.
    pub fn settings_tab(&mut self, ui: &mut egui::Ui) {
        let mut now = self.config.patterns_change_now;
        let mut send = self.config.param_send;
        let reset = settings_view::show(ui, &mut now, &mut send);
        if reset {
            self.midi_input.reset_map();
        }
        if reset || now != self.config.patterns_change_now || send != self.config.param_send {
            self.config.param_send = send;
            self.control.set_param_send(send);
            self.config.patterns_change_now = now;
            self.midi_input.set_pattern_change(pattern_change(now));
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

    /// Writes what changed of the settings, the live program and the history.
    pub fn save(&mut self) {
        self.save_config();
        self.deck.persist();
    }

    /// Before the last [`Self::save`]: stops on the program that is being browsed, and
    /// lets go of the MIDI output.
    pub fn close(&mut self) {
        self.deck.keep_browsed();
        self.deck.history.settle();
        self.deck.record();
        self.control.output.connect(None);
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

    /// The deck, and what plays its programs.
    fn player(&mut self, host: &HostState) -> (&mut PatchDeck, TalosPlayer<'_>) {
        let player = TalosPlayer {
            control: &self.control,
            muted: host.synth_muted(),
        };
        (&mut self.deck, player)
    }

    /// The pattern editor, and the live patterns with what plays them.
    fn sequencer(&mut self, host: &HostState) -> (&mut PatternView, TalosSequencer<'_>) {
        let sequencer = TalosSequencer {
            program: &mut self.deck.patch,
            control: &self.control,
            playback: self.playback,
            followed_bpm: self
                .clock
                .filter(|_| host.desktop.midi.clock_mode.receives_clock())
                .and_then(|clock| clock.learned_bpm),
        };
        (&mut self.pattern_view, sequencer)
    }
}

fn pattern_change(now: bool) -> PatternChange {
    if now {
        PatternChange::Now
    } else {
        PatternChange::LoopEnd
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use eframe::egui;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use noctum_core::midi::clock::MidiClockMode;
    use noctum_desktop_core::{
        computer_keyboard::KeyboardNote,
        config::SettingsFile,
        host::{HostState, Tab},
        mcp::op::McpOp,
        midi::{
            InputContext, MidiInputEntry, MidiInputFlags, Player, SharedMidiClockMode,
            offline::{OfflinePorts, PortEvent},
        },
        render::Monitor,
    };
    use noctum_talos::{FACTORY_KITS, Kit, Model, ParamId, VoiceParam};

    use crate::{
        config::{self, INSTRUMENT},
        engine::{EngineAudio, EngineBridge, Feedback},
        instrument::Talos,
        test_engine::{TestEngine, take_commands, test_engine, with_hit},
    };

    #[test]
    fn a_new_engine_gets_the_whole_program() {
        let mut fixture = Fixture::new();
        fixture.host.master_volume = 0.0;
        fixture.host.desktop.midi.clock_mode = MidiClockMode::Slave;
        let program = FACTORY_KITS[2].program();
        fixture.talos.deck.patch = program.clone();
        fixture.talos.audio_started(&fixture.host);
        fixture.play();
        assert_eq!(fixture.engine.kit(), &program.kit);
        assert_eq!(fixture.engine.patterns(), Some(&program.patterns));
        assert_eq!(fixture.engine.midi_clock_mode(), MidiClockMode::Slave);
        fixture.engine.press(0, 1.0);
        assert_eq!(fixture.play(), 0.0);
    }

    #[test]
    fn silence_and_the_volume_reach_the_engine() {
        let mut fixture = Fixture::new();
        fixture.talos.start(&fixture.host);
        fixture.play();
        fixture.host.monitor = Monitor::Off;
        fixture.talos.mute_changed(&fixture.host);
        fixture.play();
        // Neither the slider nor a controller plays while it is silent.
        fixture.talos.master_volume_changed(&fixture.host);
        fixture.hears(&[0xb0, 7, 127]);
        fixture.hears(&[0x90, 36, 127]);
        assert_eq!(fixture.play(), 0.0);

        fixture.host.monitor = Monitor::Synth;
        fixture.talos.mute_changed(&fixture.host);
        fixture.play();
        fixture.hears(&[0x90, 36, 127]);
        assert!(fixture.play() > 0.01);
        fixture.hears(&[0xb0, 7, 0]);
        fixture.tick();
        assert_eq!(fixture.host.master_volume, 0.0);
    }

    #[test]
    fn the_hardware_gets_pads_and_changes_until_talos_is_left() {
        let ports = OfflinePorts::install();
        ports.plug("Mini");
        let mut fixture = Fixture::new();
        let output = fixture.host.desktop.midi.output_mut(INSTRUMENT);
        output.port = Some("Mini".to_owned());
        fixture.talos.start(&fixture.host);
        ports.take_events();
        let sent = || {
            let events = ports.take_events().into_iter();
            let sent = events.filter_map(|event| match event {
                PortEvent::Sent(_, message) => Some(message),
                _ => None,
            });
            sent.collect::<Vec<_>>()
        };

        fixture.talos.note(KeyboardNote::On {
            note: 1,
            velocity: 1.0,
        });
        fixture.talos.note(KeyboardNote::Off { note: 1 });
        fixture.set(json!({ "voice_1_level": 1.0, "voice_1_tune": 0.1 }));
        assert_eq!(
            sent(),
            [
                vec![0x90, 38, 127],
                vec![0x80, 38, 0],
                vec![0xb0, 12, 13],
                vec![0xb0, 70, 127]
            ]
        );
        fixture.talos.leave();
        assert!(!ports.has_open_outputs());
    }

    #[test]
    fn a_controller_moves_the_kit_and_what_it_learnt_is_saved() {
        let mut fixture = Fixture::new();
        let tune = ParamId::Voice(4, VoiceParam::Tune);
        fixture.talos.midi_input.learn(Some(tune));
        fixture.hears(&[0xb0, 21, 127]);
        fixture.tick();
        assert_eq!(fixture.talos.program().kit.param(tune), 1.0);
        assert_eq!(fixture.saved()["cc_map"]["voice_5_tune"], 21);

        fixture.reopen();
        fixture.hears(&[0xb0, 21, 0]);
        fixture.tick();
        assert_eq!(fixture.talos.program().kit.param(tune), 0.0);
    }

    /// Selecting is playing: it neither fills the history nor marks the program.
    #[test]
    fn a_low_note_selects_a_pattern_here_and_in_the_engine() {
        let mut fixture = Fixture::new();
        fixture.load(0);
        fixture.tick();
        let entries = fixture.talos.deck.history.entries().len();
        for round in [1, 0, 1] {
            fixture.hears(&[0x90, round, 100]);
            fixture.tick();
            fixture.play();
            let patterns = &fixture.talos.program().patterns;
            assert_eq!(patterns.selected_index(), round);
            assert_eq!(fixture.engine.patterns(), Some(patterns));
        }
        fixture.tick();
        let deck = &fixture.talos.deck;
        assert_eq!(deck.history.entries().len(), entries);
        assert!(!deck.store.is_modified(&deck.patch));
    }

    #[test]
    fn a_program_change_loads_a_factory_kit_by_its_number() {
        let mut fixture = Fixture::new();
        fixture.talos.start(&fixture.host);
        let mut names = FACTORY_KITS.map(|kit| kit.name);
        names.sort_unstable();
        for (number, name) in (0..).zip(names) {
            fixture.load(number);
            let loaded = fixture.talos.deck.store.loaded_name();
            assert_eq!(loaded, format!("Factory/{name}"));
            let program = fixture.talos.program().clone();
            fixture.play();
            assert_eq!(fixture.engine.kit(), &program.kit);
            assert_eq!(fixture.engine.patterns(), Some(&program.patterns));
        }
        // There is none with this number.
        let before = fixture.talos.program().clone();
        fixture.load(100);
        assert_eq!(fixture.talos.program(), &before);
    }

    #[test]
    fn the_space_bar_plays_a_pattern_and_editor_keys_change_it() {
        let mut fixture = Fixture::new();
        fixture.talos.set_patch(with_hit(0, 0));
        fixture.tick();
        fixture.press(egui::Key::Space);
        fixture.play();
        assert!(fixture.engine.sequencer_running());

        fixture.host.tab = Tab::Sequencer;
        fixture.press(egui::Key::Enter);
        fixture.play();
        let patterns = fixture.talos.program().patterns.clone();
        assert!(!patterns.selected().rows[0].note_steps()[0].on);
        assert_eq!(fixture.engine.patterns(), Some(&patterns));
        fixture.tick();
        fixture.talos.undo(&fixture.host);
        assert_eq!(fixture.talos.program(), &with_hit(0, 0));
        fixture.play();
        assert!(fixture.engine.sequencer_running());

        fixture.talos.stop_all();
        fixture.play();
        assert!(!fixture.engine.sequencer_running());
    }

    /// The whole way: a pad, the engine that records, the row of its voice.
    #[test]
    fn a_recorded_pad_is_written_into_its_row_and_saved() {
        let mut fixture = Fixture::new();
        fixture.talos.start(&fixture.host);
        fixture.talos.control.engine.record_pattern(true);
        for on in [true, false] {
            fixture.talos.note(if on {
                KeyboardNote::On {
                    note: 5,
                    velocity: 0.5,
                }
            } else {
                KeyboardNote::Off { note: 5 }
            });
            fixture.play();
        }
        while let Some(key) = fixture.engine.pop_recorded_key() {
            let feedback = &mut fixture.audio.feedback;
            feedback.push(Feedback::RecordedKey(key)).unwrap();
        }
        fixture.tick();
        let written = fixture.talos.program().clone();
        let rows = &written.patterns.selected().rows;
        assert_eq!(rows.len(), 8);
        let hit = |row: usize| rows[row].note_steps()[0].on;
        assert!(hit(5) && !hit(0));
        fixture.play();
        assert_eq!(fixture.engine.patterns(), Some(&written.patterns));
        fixture.talos.close();
        fixture.talos.save();
        fixture.reopen();
        assert_eq!(fixture.talos.program(), &written);
    }

    #[test]
    fn what_a_tool_sets_reaches_the_panel_the_engine_and_the_history() {
        let mut fixture = Fixture::new();
        fixture.talos.start(&fixture.host);
        fixture.play();
        fixture.set(json!({ "voice_2_model": "plate", "bpm": 90, "voice_2_mute": true }));
        fixture.play();
        let program = fixture.talos.program().clone();
        let voice = program.kit.voices[1];
        assert_eq!((voice.model, voice.mute), (Model::Plate, true));
        assert_eq!(fixture.engine.kit(), &program.kit);

        // So many go as one kit, which the queue always has room for.
        let all = ParamId::all().map(ParamId::spec);
        let all = all.map(|spec| (spec.key.to_owned(), json!(spec.min)));
        fixture.set(Value::Object(all.collect()));
        assert_eq!(fixture.audio.commands.slots(), 1);
        fixture.play();
        assert_eq!(fixture.engine.kit(), &fixture.talos.program().kit);
        fixture.talos.undo(&fixture.host);
        assert_eq!(fixture.talos.program(), &program);
        for wrong in [
            json!({ "voice_1_model": "Saw" }),
            json!({ "voice_9_level": 1 }),
        ] {
            assert!(fixture.try_set(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_program_and_its_history_come_back() {
        let mut fixture = Fixture::new();
        fixture.tick();
        let before = fixture.talos.program().clone();
        fixture.talos.deck.patch.kit = Kit {
            drive: 0.7,
            ..before.kit
        };
        let after = fixture.talos.program().clone();
        fixture.talos.close();
        fixture.talos.save();
        fixture.reopen();
        assert_eq!(fixture.talos.program(), &after);
        fixture.talos.undo(&fixture.host);
        assert_eq!(fixture.talos.program(), &before);
    }

    struct Fixture {
        dir: TempDir,
        ctx: egui::Context,
        host: HostState,
        talos: Talos,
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
            let talos = Talos::new(bridge, config, &host);
            talos.engine.control.play_program(talos.program());
            Self {
                talos,
                ctx: egui::Context::default(),
                dir,
                host,
                audio,
                engine: test_engine(),
            }
        }

        fn reopen(&mut self) {
            let dir = std::mem::replace(&mut self.dir, tempfile::tempdir().unwrap());
            *self = Self::open(dir);
        }

        fn tick(&mut self) {
            self.talos.tick(&self.ctx, &mut self.host);
        }

        /// As a Program Change does.
        fn load(&mut self, number: u8) {
            self.hears(&[0xc0, number]);
            self.tick();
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
            self.talos.mcp(&mut self.host, op).map(drop)
        }

        fn hears(&self, message: &[u8]) {
            let mut entry = MidiInputEntry::new("Keys");
            entry.patches = true;
            let context = InputContext {
                port: "Keys".to_owned(),
                player: Player::input(0),
                flags: MidiInputFlags::from_entry(&entry, false),
                clock_mode: SharedMidiClockMode::new(MidiClockMode::Off),
            };
            context.deliver(&mut self.talos.midi_input().receiver(), 0, message);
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
            let talos = &mut self.talos;
            talos.take_keys(&self.ctx, &mut input, false, &self.host);
            talos.apply_keys(&self.ctx, &self.host);
        }

        /// The loudest sample of the next quarter of a second.
        fn play(&mut self) -> f32 {
            self.talos.finish_tick(&self.ctx, &self.host);
            take_commands(&mut self.audio, &mut self.engine);
            let mut output = vec![0.0; 12_000];
            self.engine.process_interleaved(&mut output, 1);
            output
                .iter()
                .fold(0.0, |peak, sample| peak.max(sample.abs()))
        }

        fn saved(&self) -> Value {
            let path = self.dir.path().join("talos/config.json");
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
        }
    }
}
