//! [`Hesper`]: the instrument as the desktop app sees it.

use std::{collections::BTreeSet, path::Path, sync::Arc};

use eframe::egui;
use parking_lot::Mutex;

use noctum_core::{
    dsp::{BandlimitingMethod, FilterType},
    midi::clock::MidiClockMode,
};
use noctum_hesper::instrument::{LayerId, Program, RecordedKey, SourceEngineKind};

use noctum_desktop_core::{
    computer_keyboard::KeyboardNote,
    config::MidiSettings,
    host::{EngineStatus, HostState, InstrumentInfo, NewSession, Tab},
    library::{ItemKind, LibraryPath},
    mcp::{buffers::Buffers, library::LibraryTools, op::McpOp},
    midi::InputChanges,
    patches::history::Source,
    sequencer::{PatternKey, PatternView, play_or_stop, take_keys, take_play_key},
    settings::MidiState,
};
use noctum_hesper::instrument::{PARAM_POSITIONS, preset};

use crate::{
    audio_render::EngineOptions,
    config::{Config, HesperConfig, INSTRUMENT},
    engine::{MidiUiUpdate, SequencerPlaybackStatus, SynthBridge},
    mcp::{
        RenderSnapshot,
        answer::{Reply, answer},
        dispatch::{self, BufferedProgram, McpContext},
        op::HesperOp,
    },
    midi::{self, MidiInput},
    patch_format::History,
    patch_player::{self, HesperPlayer, PatchDeck},
    patch_store,
    render_threads::RenderThreads,
    ui::{
        analysis::{self, AnalysisViews, DesignState},
        params::{self, ParamsState, layer_index},
        sequencer::{self, HesperSequencer},
        settings_view,
    },
};

/// Hesper on the UI thread. The app calls its methods in the order of
/// a frame: [`Self::take_keys`], [`Self::tick`], [`Self::mcp`] for each call that
/// waits, [`Self::finish_tick`], [`Self::undo`] or
/// [`Self::redo`], [`Self::apply_keys`], then the page of the tab.
pub struct Hesper {
    engine: SynthBridge,
    config: Config,
    /// The live program with its library, history and browser.
    deck: PatchDeck,
    /// The last received program that could not be stored, and what the patch bar
    /// was told, to take that back once it is stored.
    failed_import: Option<(LibraryPath, String)>,
    edit_layer: LayerId,
    params_state: ParamsState,
    pattern_view: PatternView,
    /// Whether this frame's input had the key for play and stop.
    play_key: bool,
    /// Keys of the pattern editor, likewise.
    pattern_keys: Vec<PatternKey>,
    filter_type: Arc<Mutex<FilterType>>,
    design: Arc<Mutex<DesignState>>,
    /// Render threads of the audio session, which change with the next one.
    threads_in_use: RenderThreads,
    midi_input: MidiInput,
    /// Patches the MCP server created this session; it may save them again.
    mcp_created_patches: BTreeSet<String>,
    /// Working copies the AI edits and compares before applying one.
    mcp_buffers: Buffers<BufferedProgram>,
}

impl Hesper {
    pub const INFO: InstrumentInfo = InstrumentInfo {
        name: "Hesper",
        folder: INSTRUMENT,
        sequencer: true,
        pads: 0,
        analysis_tabs: analysis::TABS,
    };

    /// Opens the patches beside the settings file of `config`, and gives the engine
    /// its volume, so that a MIDI input can play. [`Self::start`] does the rest.
    ///
    /// Start the audio with `engine` first: what this sends waits in its queue.
    pub fn new(engine: SynthBridge, config: Config, host: &HostState) -> Self {
        let filter_type = Arc::new(Mutex::new(config.filter_type));
        if !host.synth_muted() {
            engine
                .control
                .set_master_volume_audio_only(host.master_volume);
        }

        let mut design = DesignState::default();
        config.analysis.apply_to(&mut design);

        let dir = config.path().parent().unwrap_or(Path::new(""));
        let deck = PatchDeck::new(
            patch_store::open_at(dir),
            History::load(dir),
            config.browser.clone(),
            Program::default(),
        );
        let mut params_state = ParamsState::default();
        let (source_engine, blep_method) = restore_oscillator_selection(&config);
        params_state.source_engine = source_engine;
        params_state.blep_method = blep_method;

        Self {
            deck,
            failed_import: None,
            edit_layer: LayerId::A,
            params_state,
            pattern_view: PatternView::default(),
            play_key: false,
            pattern_keys: Vec::new(),
            filter_type,
            design: Arc::new(Mutex::new(design)),
            threads_in_use: config.settings.render_threads,
            midi_input: MidiInput::new(engine.control.clone(), dir),
            engine,
            config,
            mcp_created_patches: BTreeSet::new(),
            mcp_buffers: Buffers::default(),
        }
    }

    /// The folder with its files.
    pub fn folder(&self) -> &Path {
        self.config.path().parent().unwrap_or(Path::new(""))
    }

    /// What the app's MIDI inputs play Hesper with. They are opened before
    /// [`Self::start`].
    pub fn midi_input(&self) -> MidiInput {
        self.midi_input.clone()
    }

    /// When the app starts and whenever Hesper is selected again: connects the MIDI
    /// output of the app's settings, and plays the patch as it was left, on the output
    /// too.
    pub fn start(&mut self, host: &HostState) {
        self.deck
            .store
            .set_factory_editable(host.desktop.edit_factory_patches);
        let (control, settings) = (&self.engine.control, &self.config.settings);
        if control.output_muted() && !host.synth_muted() {
            control.set_output_muted(false);
        }
        let midi = &host.desktop.midi;
        control.set_midi_clock_mode(midi.clock_mode);
        control.set_multi_mode(settings.multi_mode());
        let output = midi.output(INSTRUMENT);
        control.set_midi_output_clock_mode(output.clock_mode);
        control.midi_output().set_channel(output.channel);
        control.set_midi_output_port(output.port.as_deref());

        // Once the output is there, which gets the patch from this alone.
        control.load_program_respecting_mute(&self.deck.patch, host.synth_muted());
        control.set_reverb_algorithm(settings.reverb_algorithm);
        control.set_blep_method(self.params_state.blep_method);
        control.set_source_engine(self.params_state.source_engine);
        if self.edit_layer != LayerId::A {
            control.midi_output().send_edit_layer(self.edit_layer);
        }
    }

    /// Another instrument is selected: ends all that is held, here and on the MIDI
    /// output, and closes the output. [`Self::start`] is what follows, if Hesper is
    /// selected again.
    pub fn leave(&mut self) {
        let SynthBridge { control, view } = &self.engine;
        control.stop_all();
        control.set_midi_output_port(None);
        control.midi_output().forget_program();
        view.forget_playback();
    }

    /// The engine that the present settings ask for.
    pub fn engine_options(&self) -> EngineOptions {
        self.config
            .settings
            .engine_options(*self.filter_type.lock())
    }

    /// Brings the engine of a new audio session to the live patch and the
    /// settings. After a restart the patch also goes to the MIDI output again; the
    /// first session and a recovered one leave the hardware as it is, since it has
    /// the patch.
    pub fn audio_started(&mut self, host: &HostState, session: NewSession) {
        let settings = &self.config.settings;
        // With an error it is the session from before that started again.
        if host.audio.error.is_none() {
            self.threads_in_use = settings.render_threads;
        }
        let control = &self.engine.control;
        let (patch, layer, muted) = (&self.deck.patch, self.edit_layer, host.synth_muted());
        if session == NewSession::Restarted {
            control.all_notes_off();
            control.reload_program_preserving_edit(patch, layer, muted);
        } else {
            control.reload_engine(patch, layer, muted);
        }
        if !host.synth_muted() {
            control.set_master_volume_audio_only(host.master_volume);
        }
        control.set_filter_oversampling(settings.filter_oversampling);
        control.set_control_divisor(settings.control_divisor);
        control.set_reverb_algorithm(settings.reverb_algorithm);
        control.set_two_pole_self_oscillation(settings.two_pole_self_oscillation);
        control.set_filter_output_saturation(settings.filter_output_saturation);
        control.set_filter_type(*self.filter_type.lock());
        control.set_source_engine(self.params_state.source_engine);
        control.set_blep_method(self.params_state.blep_method);
        control.set_midi_clock_mode(host.desktop.midi.clock_mode);
        control.set_multi_mode(settings.multi_mode());
    }

    /// Plays a note of the computer keyboard, here and on the MIDI output.
    pub fn note(&self, note: KeyboardNote) {
        match note {
            KeyboardNote::On { note, velocity } => self.engine.control.note_on(note, velocity),
            KeyboardNote::Off { note } => self.engine.control.note_off(note),
        }
    }

    /// Ends every note, here and on the MIDI output, where pedals, wheels and the
    /// sequencer come to rest too.
    pub fn stop_all(&self) {
        self.engine.control.stop_all();
    }

    /// Ends what the MIDI inputs hold and cannot end themselves after `changes`.
    pub fn midi_inputs_changed(&self, changes: &InputChanges) {
        let control = &self.engine.control;
        for &cut_off in &changes.cut_off {
            control.midi_output().release_input(cut_off);
        }
        if changes.other_channel {
            control.all_notes_off();
        }
    }

    /// Takes the master volume that the user just set, and sends it to the MIDI
    /// output. While muted it changes nothing that sounds.
    pub fn master_volume_changed(&self, host: &HostState) {
        if host.synth_muted() {
            self.engine.control.set_master_volume_audio_only(0.0);
        } else {
            self.engine.control.set_master_volume(host.master_volume);
        }
    }

    /// Falls silent or plays again, after the user chose what to hear. The MIDI
    /// output is not told.
    pub fn mute_changed(&self, host: &HostState) {
        let control = &self.engine.control;
        if host.synth_muted() {
            control.mute_all_layers();
        } else {
            control.set_output_muted(false);
            control.set_master_volume_audio_only(host.master_volume);
        }
    }

    pub fn status(&self) -> EngineStatus {
        let view = &self.engine.view;
        EngineStatus {
            active_voices: view.active_voices(),
            total_voices: view.total_voices(),
            sequencing: self
                .sequencer_playback()
                .iter()
                .any(|status| status.running || status.recording),
        }
    }

    /// Takes the keys that have a use on `host.tab` from the input of the main
    /// window, before anything else reads them. `typing` is whether a text field
    /// has the keyboard.
    pub fn take_keys(
        &mut self,
        ctx: &egui::Context,
        input: &mut egui::RawInput,
        typing: bool,
        host: &HostState,
    ) {
        // The patch browser is on the Sound tab, and takes the arrows first.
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
        if on_sequencer || self.deck.patch.patterns.layer(self.edit_layer).has_rows() {
            self.play_key = take_play_key(input);
        }
    }

    /// Once a frame, before anything is drawn. The order matters: what the
    /// engine and MIDI report changes the patch, then the history looks at it,
    /// then the MCP tools change it under their own names ([`Self::mcp`]), and
    /// [`Self::finish_tick`] does the rest.
    pub fn tick(&mut self, ctx: &egui::Context, host: &mut HostState) {
        self.deck
            .store
            .set_factory_editable(host.desktop.edit_factory_patches);
        self.engine.view.drain_feedback();
        for RecordedKey { layer, key } in self.engine.view.take_recorded_keys() {
            let playback = self.sequencer_playback();
            let mut host =
                HesperSequencer::new(&mut self.deck.patch, &self.engine.control, playback);
            self.pattern_view
                .record_key(&mut host, layer_index(layer), key);
        }

        let mut midi_updates = Vec::new();
        self.engine
            .view
            .drain_midi_ui_updates(|update| midi_updates.push(update));
        for update in midi_updates {
            self.apply_midi_ui_update(update, host);
        }
        if !self.pattern_view.is_drawing(ctx) {
            self.deck
                .record_labelled(self.pattern_view.take_change().as_deref());
        }
    }

    /// Does what waits, once the MCP tools have had their turn. The MIDI output
    /// sends last what all of the frame left to send.
    pub fn finish_tick(&mut self, ctx: &egui::Context, host: &HostState) {
        self.import_programs();

        let (deck, mut player) = self.player(host);
        deck.tick(ctx, &mut player);

        self.engine.control.midi_output().tick();

        if host.synth_muted() {
            self.engine.control.mute_all_layers();
        }
    }

    pub fn undo(&mut self, host: &HostState) {
        let (deck, mut player) = self.player(host);
        deck.undo(&mut player);
    }

    pub fn redo(&mut self, host: &HostState) {
        let (deck, mut player) = self.player(host);
        deck.redo(&mut player);
    }

    /// Does what the keys of [`Self::take_keys`] are for, so that this frame
    /// already shows it.
    pub fn apply_keys(&mut self, ctx: &egui::Context) {
        let layer = layer_index(self.edit_layer);
        for key in std::mem::take(&mut self.pattern_keys) {
            let playback = self.sequencer_playback();
            let mut host =
                HesperSequencer::new(&mut self.deck.patch, &self.engine.control, playback);
            let copied = self.pattern_view.handle_key(key, &mut host, layer);
            if let Some(text) = copied {
                ctx.copy_text(text);
            }
        }
        if std::mem::take(&mut self.play_key) {
            let playback = self.sequencer_playback();
            let mut host =
                HesperSequencer::new(&mut self.deck.patch, &self.engine.control, playback);
            play_or_stop(&mut host, layer);
        }
    }

    pub fn sound_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        let sequencer_playback = self.sequencer_playback();
        params::show(
            ui,
            &mut self.params_state,
            &mut self.deck,
            &mut self.edit_layer,
            self.engine.view.layer_playback_status(),
            sequencer_playback,
            &mut self.pattern_view,
            &self.engine.control,
            &mut self.filter_type.lock(),
            host.desktop.midi.output(INSTRUMENT).port.as_deref(),
            host.synth_muted(),
        );
    }

    pub fn sequencer_tab(&mut self, ui: &mut egui::Ui, host: &HostState) {
        let sequencer_playback = self.sequencer_playback();
        sequencer::show(
            ui,
            &mut self.pattern_view,
            &mut self.deck.patch,
            &mut self.edit_layer,
            &self.engine.control,
            self.engine.view.layer_playback_status(),
            sequencer_playback,
            host.synth_muted(),
        );
    }

    /// The live program in the preset format, for a device.
    pub fn device_program(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        let patch = &self.deck.patch;
        preset::write(&patch.patch, &patch.patterns, &mut bytes)
            .map_err(|error| format!("The patch could not be written: {error:?}"))?;
        Ok(bytes)
    }

    /// Makes a program from a device the live one, as Init does.
    pub fn load_device_program(&mut self, host: &HostState, bytes: &[u8]) -> Result<(), String> {
        let mut program = Program::default();
        let omissions = preset::read(bytes, &mut program.patch, &mut program.patterns)
            .map_err(|error| format!("The program could not be read: {error:?}"))?;
        if omissions.any() {
            return Err("This app cannot play the program whole.".to_owned());
        }
        self.edit_layer = LayerId::A;
        let (deck, mut player) = self.player(host);
        deck.keep_browsed();
        deck.receive(&mut player, program);
        deck.record_labelled(Some("Fetched from the device"));
        Ok(())
    }

    /// Takes a value that a device turned.
    pub fn apply_device_param(&mut self, layer: u8, position: u32, value: f32) {
        let layer = match layer {
            0 => LayerId::A,
            1 => LayerId::B,
            _ => return,
        };
        let Some(&id) = PARAM_POSITIONS.get(position as usize) else {
            return;
        };
        self.deck.patch.layer_mut(layer).set_param(id, value);
        self.engine.control.set_param_from_device(layer, id, value);
        self.deck.record();
    }

    /// Hesper's part of the Settings page, with lists `list_height` high.
    pub fn settings_tab(&mut self, ui: &mut egui::Ui, list_height: f32) {
        let filter_type = *self.filter_type.lock();
        let render_threads: Vec<_> = RenderThreads::choices().collect();
        settings_view::show(
            ui,
            &mut self.config.settings,
            filter_type,
            &self.engine.control,
            &render_threads,
            list_height,
        );
    }

    /// Whether a setting needs a new audio session.
    pub fn audio_pending(&self) -> bool {
        self.config.settings.render_threads != self.threads_in_use
    }

    pub fn midi_state(&self) -> MidiState {
        let output = self.engine.control.midi_output();
        output.refresh_available_ports();
        MidiState {
            output: Some(output.connection_state()),
            output_clock: true,
            clock: self.engine.control.clock_status_for_ui(),
            channels_set_by: self.config.settings.multi_mode().map(|_| "Multi Mode"),
        }
    }

    /// Connects the MIDI output of the app's settings, or none.
    pub fn connect_midi_output(&self, host: &HostState) {
        let output = host.desktop.midi.output(INSTRUMENT);
        self.engine
            .control
            .set_midi_output_port(output.port.as_deref());
    }

    /// Follows the clock and the output's channel after the page changed the MIDI
    /// settings from `previous`.
    pub fn follow_midi_settings(&self, host: &HostState, previous: &MidiSettings) {
        let control = &self.engine.control;
        let midi = &host.desktop.midi;
        if midi.clock_mode != previous.clock_mode {
            control.set_midi_clock_mode(midi.clock_mode);
        } else if midi.clock_source != previous.clock_source && midi.clock_mode.receives_clock() {
            // What was learned from the other source ends.
            control.set_midi_clock_mode(MidiClockMode::Off);
            control.set_midi_clock_mode(midi.clock_mode);
        }
        let (output, previous) = (midi.output(INSTRUMENT), previous.output(INSTRUMENT));
        if output.clock_mode != previous.clock_mode {
            control.set_midi_output_clock_mode(output.clock_mode);
        }
        if output.channel != previous.channel {
            control.midi_output().set_channel(output.channel);
        }
    }

    /// Answers a call of an MCP tool against the live patch, its library or a
    /// buffer. The history has the change under the name of the tool.
    pub fn mcp(&mut self, host: &mut HostState, op: McpOp) -> Result<Reply, String> {
        answer(op, |op| self.run_mcp_op(host, op))
    }

    /// Makes the sound of a comparison the live one, for the tool `apply_attempt`.
    pub fn apply_attempt(
        &mut self,
        host: &mut HostState,
        attempt: RenderSnapshot,
    ) -> Result<Reply, String> {
        self.run_mcp_op(
            host,
            HesperOp::ApplyPatch {
                patch: Box::new(attempt.patch),
                edit_layer: attempt.edit_layer,
                filter_type: attempt.filter_type,
            },
        )
    }

    /// The views of [`InstrumentInfo::analysis_tabs`].
    pub fn analysis_views(&self) -> AnalysisViews {
        AnalysisViews {
            state: self.design.clone(),
            filter_type: self.filter_type.clone(),
            control: self.engine.control.clone(),
        }
    }

    /// Writes what changed of the settings, the live patch and the history.
    pub fn save(&mut self) {
        self.config.analysis.set_design(&self.design.lock());
        self.config.filter_type = *self.filter_type.lock();
        self.config.browser = self.deck.browser_settings().clone();
        let settings = &mut self.config.settings;
        settings.source_engine_id = self.params_state.source_engine.id().to_owned();
        settings.blep_method_id = Some(self.params_state.blep_method.id().to_owned());
        self.config.save();
        self.deck.persist();
    }

    /// Before the last [`Self::save`]: stops on the patch that is being browsed,
    /// and lets go of the MIDI output, where nothing is held after this.
    pub fn close(&mut self) {
        // Quitting on a patch is stopping on it.
        self.deck.keep_browsed();
        self.deck.history.settle();
        self.deck.record();
        self.engine.control.set_midi_output_port(None);
    }

    fn sequencer_playback(&self) -> [SequencerPlaybackStatus; 2] {
        [LayerId::A, LayerId::B].map(|layer| self.engine.view.sequencer_playback_status(layer))
    }

    /// The deck, and what plays its patches.
    fn player(&mut self, host: &HostState) -> (&mut PatchDeck, HesperPlayer<'_>) {
        (
            &mut self.deck,
            HesperPlayer {
                engine: &self.engine.control,
                edit_layer: &mut self.edit_layer,
                muted: host.synth_muted(),
            },
        )
    }

    fn apply_midi_ui_update(&mut self, update: MidiUiUpdate, host: &mut HostState) {
        match update {
            MidiUiUpdate::Program(program) => {
                self.deck.patch = *program;
                self.edit_layer = LayerId::A;
            }
            MidiUiUpdate::ProgramChange(loaded) => patch_player::show_midi_program(
                &mut self.deck,
                &mut HesperPlayer {
                    engine: &self.engine.control,
                    edit_layer: &mut self.edit_layer,
                    muted: host.synth_muted(),
                },
                *loaded,
            ),
            MidiUiUpdate::ProgramChangeFailed(error) => self.deck.store.last_error = Some(error),
            MidiUiUpdate::EditLayer(layer) => self.edit_layer = layer,
            MidiUiUpdate::LayerMode(mode) => self.deck.patch.mode = mode,
            MidiUiUpdate::SplitPoint(split_point) => self.deck.patch.set_split_point(split_point),
            MidiUiUpdate::MasterVolume(volume) => {
                if !host.synth_muted() {
                    host.master_volume = volume.clamp(0.0, 1.0);
                }
            }
            MidiUiUpdate::Param {
                target,
                param,
                value,
            } => {
                let Some(layer) = LayerId::from_target(target, self.edit_layer) else {
                    return;
                };
                self.deck.patch.layer_mut(layer).set_param(param, value);
            }
            MidiUiUpdate::Modulation {
                target,
                route,
                parameter,
            } => {
                let Some(layer) = LayerId::from_target(target, self.edit_layer) else {
                    return;
                };
                self.deck
                    .patch
                    .layer_mut(layer)
                    .set_modulation_param(route, parameter);
            }
            MidiUiUpdate::Patterns { layer, edits } => {
                let bank = self.deck.patch.patterns.layer_mut(layer);
                for edit in edits {
                    bank.apply(edit);
                }
            }
        }
    }

    /// Runs one operation of a tool, and tells the history who made the change.
    fn run_mcp_op(&mut self, host: &mut HostState, op: HesperOp) -> Result<Reply, String> {
        let mut filter_type = self.filter_type.lock();
        let mut library_changes = Vec::new();
        let mut ctx = McpContext {
            patch: &mut self.deck.patch,
            edit_layer: &mut self.edit_layer,
            library: LibraryTools {
                store: &mut self.deck.store,
                created: &mut self.mcp_created_patches,
                changes: &mut library_changes,
                allow_overwrite: host.desktop.mcp.allow_overwrite_patches,
            },
            engine: &self.engine.control,
            params_state: &mut self.params_state,
            filter_type: &mut filter_type,
            muted: host.synth_muted(),
            master_volume: &mut host.master_volume,
            filter_oversampling: self.config.settings.filter_oversampling,
            reverb_algorithm: self.config.settings.reverb_algorithm,
            sample_rate: host.audio.sample_rate,
            render_threads: self.config.settings.render_threads,
            buffers: &mut self.mcp_buffers,
            live: true,
        };
        let tool = op.tool();
        let label = op.label().map(str::to_owned);
        let reply = dispatch::handle(&mut ctx, op);
        self.deck.history.observe_labelled(
            ctx.patch,
            ctx.library.store.loaded_name(),
            Source::Ai(tool.to_owned()),
            label.as_deref(),
        );
        self.deck.library_changed(&library_changes);
        reply
    }

    /// Stores the programs that arrived by MIDI for the library.
    fn import_programs(&mut self) {
        let mut imports = Vec::new();
        self.engine
            .view
            .drain_midi_program_imports(|program| imports.push(program));
        let mut saved_any = false;
        for program in imports {
            let Some(path) = midi::midi_program_import_path(&program) else {
                self.deck.store.last_error = Some(format!(
                    "Could not import bank {} program {}: the library has no place for it",
                    program.bank(),
                    program.program()
                ));
                continue;
            };
            let source = program.source();
            let patch = program.into_stored().into_program();
            match self.deck.store.import(&path, &patch) {
                Ok(written) => {
                    saved_any = true;
                    if self
                        .failed_import
                        .take_if(|(at, _)| *at == path)
                        .is_some_and(|(_, told)| self.deck.store.last_error.as_ref() == Some(&told))
                    {
                        self.deck.store.last_error = None;
                    }
                    eprintln!("Imported {source:?} program to {written}");
                }
                Err(err) => {
                    let library = &self.deck.store.library;
                    let why = library.failure("import", ItemKind::Patch, &path, &err);
                    // A dump brings many, and the bar has room for the last.
                    eprintln!("{why}");
                    self.failed_import = Some((path, why.clone()));
                    self.deck.store.last_error = Some(why);
                }
            }
        }
        if saved_any {
            self.deck.store.refresh();
        }
    }
}

fn restore_oscillator_selection(config: &HesperConfig) -> (SourceEngineKind, BandlimitingMethod) {
    let engine =
        SourceEngineKind::from_id(&config.settings.source_engine_id).unwrap_or_else(|| {
            let fallback = SourceEngineKind::default_engine();
            eprintln!(
                "Unknown or unavailable oscillator engine {:?}; using {}",
                config.settings.source_engine_id,
                fallback.id()
            );
            fallback
        });
    let blep_method = config
        .settings
        .blep_method_id
        .as_deref()
        .and_then(BandlimitingMethod::from_id)
        .unwrap_or_else(|| {
            if let Some(id) = config.settings.blep_method_id.as_deref() {
                eprintln!(
                    "Unknown BLEP method {id:?}; using {}",
                    BandlimitingMethod::ALL[0].id()
                );
            }
            BandlimitingMethod::ALL[0]
        });
    (engine, blep_method)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use eframe::egui;
    use tempfile::TempDir;

    use noctum_core::{
        midi::clock::MidiClockMode,
        sequencer::{BankEdit, PatternEdit, RowSettings},
    };
    use noctum_desktop_core::{
        config::{DesktopSettings, SettingsFile},
        host::{HostState, NewSession, Tab},
        midi::offline::OfflinePorts,
        render::Monitor,
    };
    use noctum_hesper::instrument::GlobalParam;

    use crate::{
        config::{Config, INSTRUMENT},
        engine::{AudioCommand, SynthAudio, SynthBridge},
        instrument::Hesper,
        render_threads::RenderThreads,
    };

    #[test]
    fn the_master_volume_of_the_hardware_moves_that_of_the_app() {
        let mut app = Fixture::new();
        app.control().set_midi_master_volume(0.25);
        app.tick();
        assert_eq!(app.host.master_volume, 0.25);

        // Sent before the mute, read after it.
        app.control().set_midi_master_volume(0.5);
        app.listen_to(Monitor::External);
        app.tick();
        assert_eq!(app.host.master_volume, 0.25);
    }

    #[test]
    fn a_master_volume_set_while_muted_is_only_remembered() {
        let mut app = Fixture::new();
        app.listen_to(Monitor::Off);
        app.host.master_volume = 0.5;
        app.rev2.master_volume_changed(&app.host);
        app.tick();
        let volumes = app.engine_volumes();
        assert!(!volumes.is_empty());
        assert!(volumes.iter().all(|&volume| volume == 0.0), "{volumes:?}");

        app.listen_to(Monitor::Synth);
        assert_eq!(app.engine_volumes(), [0.5]);
        app.host.master_volume = 0.75;
        app.rev2.master_volume_changed(&app.host);
        assert_eq!(app.engine_volumes(), [0.75]);
    }

    #[test]
    fn the_first_thing_the_engine_gets_is_the_volume_of_the_app() {
        for (monitor, volume) in [(Monitor::Synth, 0.25), (Monitor::Off, 0.0)] {
            let dir = tempfile::tempdir().unwrap();
            let mut settings = DesktopSettings {
                master_volume: 0.25,
                ..DesktopSettings::default()
            };
            settings.window.monitor = monitor;
            let host = HostState::new(SettingsFile::new(PathBuf::new(), settings));
            let bridge = SynthBridge::new();
            let mut audio = bridge.rebind();
            let config = crate::load_config(dir.path()).unwrap();
            let mut rev2 = Hesper::new(bridge, config, &host);
            rev2.start(&host);

            let volumes = volumes(&mut audio);
            assert!(!volumes.is_empty());
            assert!(volumes.iter().all(|&set| set == volume), "{volumes:?}");
        }
    }

    #[test]
    fn a_new_audio_session_gets_the_volume_of_the_app() {
        let mut app = Fixture::new();
        app.host.master_volume = 0.5;
        app.start_audio(NewSession::Restarted);
        assert_eq!(app.engine_volumes(), [0.5]);

        app.host.monitor = Monitor::External;
        app.start_audio(NewSession::Restarted);
        assert_eq!(app.engine_volumes(), [0.0]);
    }

    #[test]
    fn a_session_that_fell_back_gets_the_sound_but_keeps_the_choice_waiting() {
        let mut app = Fixture::new();
        let before = app.rev2.threads_in_use;
        let chosen = RenderThreads::fixed(3);
        assert_ne!(before, chosen);
        app.rev2.config.settings.render_threads = chosen;

        app.host.master_volume = 0.5;
        app.host.audio.error = Some("no such device".into());
        app.start_audio(NewSession::Recovered);
        assert_eq!(app.engine_volumes(), [0.5]);
        assert_eq!(app.rev2.threads_in_use, before);
        assert!(app.rev2.audio_pending());

        app.host.audio.error = None;
        app.start_audio(NewSession::Restarted);
        assert_eq!(app.rev2.threads_in_use, chosen);
        assert!(!app.rev2.audio_pending());
    }

    #[test]
    fn only_a_restart_sends_the_patch_to_the_hardware_again() {
        let mut app = Fixture::new();
        for (session, cutoff, sent) in [
            (NewSession::First, 100.0, false),
            (NewSession::Recovered, 200.0, false),
            (NewSession::Restarted, 300.0, true),
        ] {
            app.rev2.deck.patch.layer_a.filter.cutoff = cutoff;
            app.start_audio(session);
            assert_eq!(app.engine_cutoff(), Some(cutoff), "{session:?}");
            let hardware = app.control().midi_output().last_program().unwrap();
            let has_it = hardware.layer_a.filter.cutoff == cutoff;
            assert_eq!(has_it, sent, "{session:?}");
        }
    }

    #[test]
    fn space_plays_where_there_is_something_to_play() {
        let mut app = Fixture::new();
        assert!(app.space_is_left(Tab::Sound, false));
        assert!(!app.space_is_left(Tab::Sequencer, false));
        assert!(app.space_is_left(Tab::Sequencer, true));

        app.rev2
            .deck
            .patch
            .patterns
            .layer_a
            .apply(BankEdit::Pattern {
                pattern: 0,
                edit: PatternEdit::InsertRow {
                    row: 0,
                    settings: RowSettings::default(),
                },
            });
        for tab in [Tab::Sound, Tab::Sequencer, Tab::Settings] {
            assert!(!app.space_is_left(tab, false));
            assert!(app.space_is_left(tab, true));
        }
    }

    #[test]
    fn what_was_saved_comes_back() {
        let mut app = Fixture::new();
        app.rev2.deck.patch.layer_a.filter.cutoff = 321.0;
        *app.rev2.filter_type.lock() = noctum_core::dsp::FilterType::PassThrough;
        app.rev2.close();
        app.rev2.save();

        let (dir, again) = (app.dir.path().to_owned(), Fixture::open(app.dir));
        assert_eq!(again.rev2.deck.patch.layer_a.filter.cutoff, 321.0);
        assert_eq!(
            again.rev2.engine_options().filter_type,
            noctum_core::dsp::FilterType::PassThrough
        );
        assert!(dir.join("history.json").exists());
    }

    #[test]
    fn the_midi_settings_of_the_app_are_followed() {
        let mut app = Fixture::new();
        let previous = app.host.desktop.midi.clone();
        let midi = &mut app.host.desktop.midi;
        midi.clock_mode = MidiClockMode::Master;
        midi.output_mut(INSTRUMENT).channel = 7;
        app.rev2.follow_midi_settings(&app.host, &previous);
        assert_eq!(app.control().midi_output().lock().channel(), 7);
        let mut modes = Vec::new();
        app.audio.control.drain(|command| {
            if let AudioCommand::Control(message) = command
                && let Some(GlobalParam::MidiClockMode(mode)) = GlobalParam::from_message(&message)
            {
                modes.push(mode);
            }
        });
        assert_eq!(modes, [MidiClockMode::Master]);
    }

    #[test]
    fn multi_mode_sets_the_channels_of_the_inputs() {
        let mut app = Fixture::new();
        assert_eq!(app.rev2.midi_state().channels_set_by, None);
        app.rev2.config.settings.multi_mode_channel = Some(0);
        let state = app.rev2.midi_state();
        assert_eq!(state.channels_set_by, Some("Multi Mode"));
        assert!(state.output.is_some());
    }

    /// The instrument as the app holds it, with its files in a temporary folder
    /// and the audio thread's end of its queues.
    struct Fixture {
        dir: TempDir,
        ctx: egui::Context,
        host: HostState,
        audio: SynthAudio,
        rev2: Hesper,
    }

    impl Fixture {
        fn new() -> Self {
            Self::open(tempfile::tempdir().unwrap())
        }

        fn open(dir: TempDir) -> Self {
            OfflinePorts::install();
            let ctx = egui::Context::default();
            let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
            let host = HostState::new(desktop);
            let bridge = SynthBridge::new();
            let audio = bridge.rebind();
            let config = Config::load(dir.path().join("config.json")).unwrap();
            let mut rev2 = Hesper::new(bridge, config, &host);
            rev2.start(&host);
            let mut app = Self {
                dir,
                ctx,
                host,
                audio,
                rev2,
            };
            app.engine_volumes();
            app
        }

        fn control(&self) -> &crate::engine::SynthControl {
            &self.rev2.engine.control
        }

        fn tick(&mut self) {
            self.rev2.tick(&self.ctx, &mut self.host);
            self.rev2.finish_tick(&self.ctx, &self.host);
        }

        fn listen_to(&mut self, monitor: Monitor) {
            self.host.monitor = monitor;
            self.rev2.mute_changed(&self.host);
        }

        fn start_audio(&mut self, session: NewSession) {
            self.audio = self.rev2.engine.rebind();
            self.rev2.audio_started(&self.host, session);
        }

        /// The cutoff of the last program that reached the engine.
        fn engine_cutoff(&mut self) -> Option<f32> {
            let mut cutoff = None;
            self.audio.control.drain(|command| {
                if let AudioCommand::Program(program, ..) = command {
                    cutoff = Some(program.layer_a.filter.cutoff);
                }
            });
            cutoff
        }

        /// The master volumes that reached the engine since the last call.
        fn engine_volumes(&mut self) -> Vec<f32> {
            volumes(&mut self.audio)
        }

        /// Whether the space bar goes on to the page, instead of starting the
        /// sequencer.
        fn space_is_left(&mut self, tab: Tab, typing: bool) -> bool {
            self.host.tab = tab;
            let mut input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: Some(egui::Key::Space),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            self.rev2
                .take_keys(&self.ctx, &mut input, typing, &self.host);
            let left = !input.events.is_empty();
            assert_eq!(std::mem::take(&mut self.rev2.play_key), !left);
            left
        }
    }

    fn volumes(audio: &mut SynthAudio) -> Vec<f32> {
        let mut volumes = Vec::new();
        audio.control.drain(|command| {
            if let AudioCommand::Control(message) = command
                && let Some(GlobalParam::MasterVolume(volume)) = GlobalParam::from_message(&message)
            {
                volumes.push(volume);
            }
        });
        volumes
    }
}
