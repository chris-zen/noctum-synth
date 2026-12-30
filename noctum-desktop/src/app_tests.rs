//! The whole app without a window or a sound card: the tests draw its frames,
//! click and type in it, and run the audio callback themselves.

use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread::{self, sleep},
    time::Duration,
};

use eframe::{
    App as _,
    egui::{self, Key, Modifiers},
};
use rtrb::RingBuffer;
use tempfile::TempDir;

use noctum_desktop_core::{
    allocations::{self, CountingAllocator},
    audio::{AppliedAudioConfig, AudioBuffers, AudioManager, OfflineAudio},
    host::Tab,
    layout_record::Screen,
    midi::offline::OfflinePorts,
    render::{HostRenderer, Monitor, RenderBridge},
};

use noctum_hesper::instrument::preset;

use crate::{
    Settings,
    app::{App, Audio},
    engine::{EngineLinks, RenderOptions, Renderer, start_offline},
    instrument::InstrumentKind,
    load_settings, open_app,
};

const SAMPLE_RATE: u32 = 48_000;
/// Tall enough that every control of a page is inside the window.
const WINDOW: egui::Vec2 = egui::vec2(1300.0, 2700.0);
const TABS: [&str; 3] = ["Sound", "Sequencer", "Settings"];
/// What the audio input brings, so that it is heard when nothing else is.
const INPUT_LEVEL: f32 = 0.001;
pub const AUDIBLE: f32 = 0.01;
/// Frames of the callbacks of [`Noctum::play`]. One is longer than a block of the
/// analysis.
const PERIODS: [usize; 5] = [128, 441, 64, 1500, 512];
/// A mute fades, for less than this many plays.
const FADED_BY: usize = 6;
const SILENT_BY: usize = 90;
/// The note of the key D on the computer keyboard.
const RECORDED_ROW: &str = "E3";

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn the_audio_callback_allocates_and_frees_nothing() {
    // On one thread everything the engine does is counted; on two, what it takes
    // to share the work.
    for threads in [1, 2] {
        let mut app = Noctum::open(folder_with(threads));
        let step = |app: &mut Noctum, what: &str| {
            let heard = app.play();
            assert_eq!(heard.allocations, 0, "{what}, {threads} threads");
            heard.peak
        };
        step(&mut app, "the patch at the start");

        // Patterns, drawn and recorded.
        app.click_bar("Keys");
        app.click_bar("Sequencer");
        app.click("+");
        app.click("Note");
        app.press(Key::Enter);
        step(&mut app, "a new row");
        app.press(Key::Space);
        assert!(step(&mut app, "a pattern that plays") > AUDIBLE);
        for key in [Key::ArrowRight, Key::Enter, Key::ArrowRight, Key::Enter] {
            app.press(key);
            step(&mut app, "steps of a pattern that plays");
        }
        app.press(Key::R);
        app.key(Key::D, true);
        step(&mut app, "a key that is recorded");
        app.key(Key::D, false);
        app.press(Key::R);
        step(&mut app, "the end of a recording");

        // Undo takes back the recorded note, then its row.
        for (shift, row_is_there) in [(false, true), (false, false), (true, true)] {
            app.shortcut(Key::Z, shift);
            step(&mut app, "undo and redo");
            app.settle();
            assert_eq!(app.shows(RECORDED_ROW), row_is_there);
        }

        // Patches.
        app.click_bar("Sound");
        app.key(Key::A, true);
        app.click("Init");
        step(&mut app, "the Init patch");
        app.click("Stack");
        app.key(Key::S, true);
        assert!(step(&mut app, "two layers") > AUDIBLE);

        // The host's part.
        app.click_bar("Analysis");
        step(&mut app, "analysis");
        assert!(!app.render.drain_audio_blocks().is_empty());
        for source in ["Both", "Ext", "Off", "Synth"] {
            app.click_bar(source);
            step(&mut app, source);
        }
        app.show_analysis(false);
        app.click_bar("Analysis");
        app.show_analysis(true);
        assert!(!app.shows("Real Time"), "the analysis is still open");
        step(&mut app, "no analysis");
        app.key(Key::S, false);
        app.key(Key::S, true);
        assert!(step(&mut app, "a note to stop") > AUDIBLE);
        app.click_bar("Stop All");
        step(&mut app, "Stop All");
        app.play_until_silent();
        // Long enough for the times to be reported.
        sleep(Duration::from_millis(1_050));
        step(&mut app, "a report of the times");
        app.settle();
        assert!(app.shows("Voices: 0/16"), "Stop All was not clicked");
        assert!(app.render.metrics().is_some(), "no report was counted");
    }
}

#[test]
fn every_tab_plays_until_stop_all() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    for tab in TABS {
        app.click_bar(tab);
        app.key(Key::A, true);
        assert!(app.play().peak > AUDIBLE, "{tab}");
        app.settle();
        assert!(!app.shows("Voices: 0/16"), "{tab}");
        app.key(Key::A, false);
    }

    app.key(Key::A, true);
    app.click_bar("Stop All");
    app.play_until_silent();
    app.settle();
    assert!(app.shows("Voices: 0/16"));
}

#[test]
fn a_source_without_the_synth_is_silent_until_it_is_back() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    app.key(Key::A, true);
    for (source, synth, input) in [
        ("Ext", false, true),
        ("Both", true, true),
        ("Off", false, false),
        ("Synth", true, false),
    ] {
        app.click_bar(source);
        for _ in 0..FADED_BY {
            app.play();
        }
        let peak = app.play().peak;
        assert_eq!(peak > AUDIBLE, synth, "{source}: {peak}");
        assert_eq!(peak > 0.0, synth || input, "{source}: {peak}");
    }
}

#[test]
fn the_app_opens_as_it_was_left() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    app.click("Stack");
    app.click_bar("Both");
    app.click_bar("Settings");
    app.click("Dark theme");
    // Not on Settings, which lists the devices of this computer.
    app.click_bar("Sequencer");
    app.click_bar("Analysis");
    app.click("Osc Design");
    let left = app.texts();
    let dir = app.quit();
    let saved = files(&dir);

    let mut app = Noctum::open(dir);
    app.settle();
    assert_eq!(app.texts(), left);
    assert!(!app.screen.ctx.global_style().visuals.dark_mode);
    // The patch has both layers.
    app.key(Key::A, true);
    assert!(app.play().peak > AUDIBLE);
    app.settle();
    assert!(app.shows("Voices: 2/16"), "{:?}", app.texts());
    app.key(Key::A, false);

    // Nothing changed, so nothing in the files does.
    assert_eq!(files(&app.quit()), saved);
}

#[test]
fn the_app_starts_no_louder_than_it_was() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    app.app.host.master_volume = 0.25;
    app.settle();
    let mut app = Noctum::open(app.quit());
    app.key(Key::A, true);
    let quiet = app.play().peak;
    app.key(Key::A, false);
    app.play_until_silent();

    // As the hardware on the MIDI output may set it. A crash follows.
    app.app.host.master_volume = 0.125;
    sleep(Duration::from_millis(1_050));
    app.settle();
    let mut app = Noctum::open(app.dir);
    app.key(Key::A, true);
    let quieter = app.play().peak;
    assert!(
        quieter > 0.0 && quieter < quiet * 0.75,
        "{quieter} after {quiet}"
    );
}

#[test]
fn the_settings_of_the_app_come_before_those_of_the_instrument() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Settings");
    let texts = app.texts();
    // The first one after the bar.
    let place = |title: &str| {
        let page = texts.iter().skip_while(|text| *text != "MIDI");
        page.clone().position(|text| text == title)
    };
    let titles = [
        "MIDI",
        "Audio",
        "MCP server (AI sound design)",
        "General",
        "Hesper",
        "Multi Mode",
        "Filter Oversampling",
        "Filter Voicing",
        "Reverb Algorithm",
        "Modulation Rate",
        "Render Threads",
    ];
    let places = titles.map(|title| place(title).unwrap_or_else(|| panic!("no {title}")));
    assert!(places.is_sorted(), "{places:?}");
    assert!(!app.app.host.restart_audio);
}

/// Hesper's file had all of it before the app had settings of its own.
#[test]
fn the_app_opens_as_an_older_build_was_left() {
    let dir = new_folder();
    let path = dir.path().join("hesper/config.json");
    let old = r#"{
        "active_tab": "Sequencer",
        "monitor": "both",
        "computer_keyboard": true,
        "settings": { "filter_oversampling": "off", "render_threads": 1 }
    }"#;
    std::fs::write(&path, old).unwrap();

    let mut app = Noctum::open(dir);
    assert!(app.shows("Restart"), "not the Sequencer");
    app.play();
    app.key(Key::A, true);
    assert!(app.play().peak > AUDIBLE, "Keys is off");
    app.key(Key::A, false);

    // The app has its own now, and leaves the old ones.
    app.click_bar("Sound");
    let dir = app.quit();
    let Settings {
        hesper, desktop, ..
    } = load_settings(dir.path()).unwrap();
    assert_eq!(desktop.instrument.as_deref(), Some("hesper"));
    assert!(desktop.window.tab == Tab::Sound && desktop.window.monitor == Monitor::Both);
    let left = hesper.unused();
    assert_eq!(
        (&left["active_tab"], &left["monitor"]),
        (&"Sequencer".into(), &"both".into())
    );
}

#[test]
fn a_new_audio_session_plays_the_sound_as_it_is() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    app.click("Stack");
    app.click_bar("Settings");
    app.click("Reconnect");
    assert!(app.audio.take_request().is_some());
    assert!(app.audio.take_request().is_none());

    // The second one falls back to the settings from before.
    for error in [None, Some("no such device".to_owned())] {
        app.start_session(error);
        app.settle();
        app.key(Key::A, true);
        assert!(app.play().peak > AUDIBLE);
        app.settle();
        assert!(app.shows("Voices: 2/16"), "{:?}", app.texts());
        app.key(Key::A, false);
    }
}

/// What the callbacks of [`Noctum::play`] did.
pub struct Heard {
    pub peak: f32,
    pub allocations: usize,
}

/// The app with its files in a temporary folder, and the audio thread's side of
/// its queues.
pub struct Noctum {
    dir: TempDir,
    screen: Screen,
    pub app: App,
    frame: eframe::Frame,
    links: EngineLinks,
    render: RenderBridge,
    pub audio: OfflineAudio<RenderOptions>,
    /// Those of the session that plays.
    options: RenderOptions,
    /// `None` while the audio is stopped.
    renderer: Option<HostRenderer<Renderer>>,
    generation: u64,
    /// Why the next session that [`Self::serve`] starts has the engine from before.
    pub session_error: Option<String>,
    /// [`Self::serve`] starts no session.
    pub no_device: bool,
}

impl Noctum {
    pub fn open(dir: TempDir) -> Self {
        OfflinePorts::install();
        Self::open_with_ports(dir)
    }

    /// With the MIDI ports that the test has installed.
    pub fn open_with_ports(dir: TempDir) -> Self {
        let screen = Screen::new(WINDOW, true);
        let cc = eframe::CreationContext::_new_kittest(screen.ctx.clone());
        let settings = load_settings(dir.path()).unwrap();
        let links = EngineLinks::default();
        let render = RenderBridge::new();
        let (manager, audio) = AudioManager::offline();
        let options = settings.render_options();
        let renderer = start_offline(&render, &links, SAMPLE_RATE as f32, &options);
        let audio_side = Audio {
            links: links.clone(),
            manager,
            render: render.clone(),
            devices: settings.desktop.audio_config(()),
        };
        let app = open_app(&cc, audio_side, settings, None);
        let mut noctum = Self {
            dir,
            screen,
            app,
            frame: eframe::Frame::_new_kittest(),
            links,
            render,
            audio,
            options,
            renderer: Some(renderer),
            generation: 0,
            session_error: None,
            no_device: false,
        };
        noctum.report_session(None);
        noctum.settle();
        noctum
    }

    /// Closes the app, and returns the folder with what it saved.
    pub fn quit(mut self) -> TempDir {
        self.app.on_exit();
        self.dir
    }

    /// Replaces the audio session, as the audio thread does. `error` is why it
    /// has the settings from before.
    pub fn start_session(&mut self, error: Option<String>) {
        self.stop_audio();
        let rate = SAMPLE_RATE as f32;
        let renderer = start_offline(&self.render, &self.links, rate, &self.options);
        self.renderer = Some(renderer);
        self.report_session(error);
    }

    /// Chooses another instrument in the selector, without the audio session that it
    /// asks for.
    pub fn choose(&mut self, kind: InstrumentKind) {
        let selected = self.app.instrument.info().name;
        self.click_bar(selected);
        self.click(kind.info().name);
    }

    /// Selects another instrument, and starts the audio session that it asks for.
    pub fn switch(&mut self, kind: InstrumentKind) {
        self.choose(kind);
        self.start_requested_session();
        self.settle();
        assert_eq!(self.app.instrument.selected(), kind);
    }

    /// Starts the audio session that the app asked for.
    pub fn start_requested_session(&mut self) {
        self.options = self.audio.take_request().expect("a session").options;
        self.start_session(None);
    }

    /// Whether the analysis is drawn inside the main window here, where it covers the
    /// bar. If not, it is drawn nowhere.
    pub fn show_analysis(&mut self, shown: bool) {
        self.screen.ctx.set_embed_viewports(shown);
        self.settle();
    }

    /// Runs `during` while another thread calls the audio callback, as a device does.
    pub fn while_audio_runs(&mut self, during: impl FnOnce(&mut Self)) {
        let mut renderer = self.renderer.take().unwrap();
        let running = AtomicBool::new(true);
        self.renderer = Some(thread::scope(|scope| {
            let audio = scope.spawn(|| {
                let mut output = vec![0.0; PERIODS[0] * 2];
                let mut runs = true;
                while runs {
                    // Once more after the end, as a device goes on: what was queued
                    // last would leave no room for what the test does next.
                    runs = running.load(Ordering::Acquire);
                    renderer.fill(&mut AudioBuffers::new(&mut output, 2, (0, 1), None));
                }
                renderer
            });
            // Also if it fails, or the scope would never end.
            let result = catch_unwind(AssertUnwindSafe(|| during(self)));
            running.store(false, Ordering::Release);
            let renderer = audio.join().unwrap();
            if let Err(panic) = result {
                resume_unwind(panic);
            }
            renderer
        }));
    }

    /// Ends the audio session. No new one starts by itself.
    pub fn stop_audio(&mut self) {
        self.renderer = None;
    }

    /// Reports that no session could be started.
    pub fn fail_session(&mut self, error: &str) {
        self.stop_audio();
        self.audio.report(AppliedAudioConfig {
            sample_rate: SAMPLE_RATE,
            error: Some(error.to_owned()),
            generation: self.generation,
            ..Default::default()
        });
    }

    fn report_session(&mut self, error: Option<String>) {
        self.generation += 1;
        self.audio.report(AppliedAudioConfig {
            sample_rate: SAMPLE_RATE,
            error,
            generation: self.generation,
            ..Default::default()
        });
    }

    /// Draws frames while `client` runs on a thread of its own, which gets the port of
    /// the MCP server. Starts the audio sessions that the app asks for meanwhile.
    pub fn serve<T: Send>(&mut self, client: impl FnOnce(u16) -> T + Send) -> T {
        self.serve_frames(client, |app| {
            app.logic();
            sleep(Duration::from_millis(1));
        })
    }

    /// Likewise, and returns the peak of what was heard meanwhile.
    pub fn serve_and_play(&mut self, client: impl FnOnce(u16) + Send) -> f32 {
        let mut peak = 0.0_f32;
        self.serve_frames(client, |app| {
            app.logic();
            peak = peak.max(app.play().peak);
        });
        peak
    }

    fn serve_frames<T: Send>(
        &mut self,
        client: impl FnOnce(u16) -> T + Send,
        mut frame: impl FnMut(&mut Self),
    ) -> T {
        let port = self.app.host.desktop.mcp.port;
        let answer = thread::scope(|threads| {
            let client = threads.spawn(move || client(port));
            while !client.is_finished() {
                frame(self);
                if let Some(request) = self.audio.take_request() {
                    let error = self.session_error.take();
                    if self.no_device {
                        self.fail_session("no device");
                        continue;
                    }
                    if error.is_none() {
                        self.options = request.options;
                    }
                    self.start_session(error);
                }
            }
            client.join()
        });
        answer.unwrap_or_else(|panic| resume_unwind(panic))
    }

    /// The part of a frame that a hidden window has too.
    pub fn logic(&mut self) {
        self.app.logic(&self.screen.ctx, &mut self.frame);
    }

    /// Where the app has its files.
    pub fn folder(&self) -> &Path {
        self.dir.path()
    }

    pub fn settle(&mut self) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.settle(|ui| draw(app, frame, ui));
    }

    /// Clicks the last text that reads `text`.
    pub fn click(&mut self, text: &str) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.click(text, |ui| draw(app, frame, ui));
    }

    /// Clicks the first text that reads `text`, which is that of the top bar.
    pub fn click_bar(&mut self, text: &str) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.click_first(text, |ui| draw(app, frame, ui));
    }

    pub fn press(&mut self, key: Key) {
        self.key(key, true);
        self.key(key, false);
    }

    pub fn key(&mut self, key: Key, pressed: bool) {
        self.key_event(key, pressed, Modifiers::NONE);
    }

    pub fn shortcut(&mut self, key: Key, shift: bool) {
        let modifiers = Modifiers {
            shift,
            ..Modifiers::COMMAND
        };
        self.key_event(key, true, modifiers);
        self.key_event(key, false, modifiers);
    }

    fn key_event(&mut self, key: Key, pressed: bool, modifiers: Modifiers) {
        let mut input = egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        self.app.raw_input_hook(&self.screen.ctx, &mut input);
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen
            .frame(input.events, &mut |ui| draw(app, frame, ui));
    }

    /// Runs the callbacks of a twentieth of a second, with sizes that a device may
    /// use and sound at the input.
    pub fn play(&mut self) -> Heard {
        let mut heard = Heard {
            peak: 0.0,
            allocations: 0,
        };
        for frames in PERIODS {
            let mut output = vec![0.0; frames * 2];
            let (mut input, mut captured) = RingBuffer::new(output.len());
            while input.push(INPUT_LEVEL).is_ok() {}
            let mut buffers = AudioBuffers::new(&mut output, 2, (0, 1), Some(&mut captured));
            let before = allocations::on_this_thread();
            self.renderer.as_mut().unwrap().fill(&mut buffers);
            heard.allocations += allocations::on_this_thread() - before;
            heard.peak = output.iter().fold(heard.peak, |peak, x| peak.max(x.abs()));
        }
        heard
    }

    /// Waits for the release and the effects of what played.
    pub fn play_until_silent(&mut self) {
        let silent = (0..SILENT_BY).any(|_| self.play().peak == 0.0);
        assert!(silent, "still heard after five seconds");
    }

    pub fn shows(&self, text: &str) -> bool {
        self.screen.texts().iter().any(|(shown, _)| shown == text)
    }

    pub fn texts(&self) -> Vec<String> {
        let texts = self.screen.texts().iter();
        texts.map(|(text, _)| text.clone()).collect()
    }
}

fn draw(app: &mut App, frame: &mut eframe::Frame, ui: &mut egui::Ui) {
    app.logic(&ui.ctx().clone(), frame);
    app.ui(ui, frame);
}

pub fn new_folder() -> TempDir {
    folder_with(1)
}

/// A folder with settings that take little time to render.
#[test]
fn a_program_from_a_device_is_the_live_patch_and_can_be_undone() {
    let mut app = Noctum::open(folder_with(1));
    app.click("Settings");
    assert!(app.shows("Noctum device"));
    let before = app.app.instrument.device_program().unwrap();
    let mut patch = Default::default();
    let mut patterns = Default::default();
    preset::read(&before, &mut patch, &mut patterns).unwrap();
    patch.layer_a.filter.cutoff = 440.0;
    let mut fetched = Vec::new();
    preset::write(&patch, &patterns, &mut fetched).unwrap();

    app.app
        .instrument
        .load_device_program(&app.app.host, &fetched)
        .unwrap();
    assert_eq!(app.app.instrument.device_program().unwrap(), fetched);
    app.app.instrument.undo(&app.app.host);
    assert_eq!(app.app.instrument.device_program().unwrap(), before);
    let host = &app.app.host;
    assert!(app.app.instrument.load_device_program(host, &[1]).is_err());

    app.choose(InstrumentKind::Talos);
    assert!(!app.shows("Noctum device"));
}

fn folder_with(render_threads: usize) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let hesper = dir.path().join("hesper");
    std::fs::create_dir(&hesper).unwrap();
    let config = format!(
        r#"{{"settings":{{"filter_oversampling":"off","render_threads":{render_threads}}}}}"#
    );
    std::fs::write(hesper.join("config.json"), config).unwrap();
    dir
}

/// The settings files in `dir` and what they hold.
fn files(dir: &TempDir) -> Vec<(PathBuf, String)> {
    ["desktop.json", "hesper/config.json"]
        .map(|name| {
            let path = dir.path().join(name);
            let contents = std::fs::read_to_string(&path).unwrap();
            (path, contents)
        })
        .to_vec()
}
