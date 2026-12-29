//! The MCP server in the whole app: a client on a thread of its own calls it over
//! HTTP, while the test draws the frames that answer it. Compared with records in
//! `mcp_records/`, which are written as those of
//! [`noctum_desktop_core::layout_record`] are.

use std::{
    fs,
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    panic::resume_unwind,
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
    thread::{scope, sleep},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tempfile::TempDir;

use noctum_desktop_core::{
    audio::{AppliedAudioConfig, AudioManager},
    layout_record::{self, Screen},
    midi::offline::OfflinePorts,
    render::RenderBridge,
};
use noctum_desktop_hesper::SynthAudio;

use crate::{
    app::{App, Audio},
    engine::EngineLinks,
    load_settings, open_app,
};

const RECORDS_DIR: &str = "src/mcp_records";
const WINDOW: eframe::egui::Vec2 = eframe::egui::vec2(1300.0, 900.0);
/// Long enough for a heavy call, such as a comparison, in a debug build on a slow
/// computer.
const READ_TIMEOUT: Duration = Duration::from_secs(120);
/// What clients are told, asked for in this order.
const LISTS: [&str; 4] = [
    "tools/list",
    "resources/list",
    "resources/templates/list",
    "prompts/list",
];

/// Calls of every tool with good and bad arguments, one after another in one app.
/// Those that render are not here, since their numbers may differ between
/// computers, nor those that show every parameter or a whole guide.
pub const CALLS: &str = include_str!("mcp_records/calls.txt");

#[test]
fn clients_are_told_the_same_as_before() {
    let told = with_client(&folder_with(json!({})), |client| {
        let mut told = json!({ "initialize": client.greeting["result"] });
        for list in LISTS {
            told[list] = client.request(list, json!({}))["result"].clone();
        }
        told
    });
    let text = serde_json::to_string_pretty(&told).unwrap();
    compare_with_record("told.json", &(without_revision(&text) + "\n"));
}

#[test]
fn every_tool_answers_as_before() {
    let dir = folder_with(json!({}));
    for path in [
        "Mine.json",
        "Users/Pad.json",
        "Factory/Prophet-Rev2/Bank 1/F1-001-Pad.json",
    ] {
        let path = dir.path().join("hesper/patches").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}").unwrap();
    }
    let mut log = with_client(&dir, |client| {
        let mut log = String::new();
        for call in CALLS.lines().filter(|line| !line.trim().is_empty()) {
            let (tool, arguments) = call.split_once(' ').unwrap();
            let arguments: Value = serde_json::from_str(arguments).unwrap();
            log += &format!("> {call}\n{}\n", client.answer(tool, arguments));
        }
        log
    });
    log += &saved_in(&dir.path().join("hesper"));
    let log = log.replace(&dir.path().display().to_string(), "{folder}");
    compare_with_record("answers.txt", &without_revision(&log));
}

#[test]
fn clients_can_list_and_call_tools() {
    with_client(&folder_with(json!({})), check_tools);
}

fn check_tools(client: &Client) {
    let greeting = &client.greeting["result"];
    assert_eq!(greeting["serverInfo"]["name"], "noctum-synth");
    let instructions = greeting["instructions"].as_str().unwrap();
    assert!(instructions.contains("C3 = middle C"));

    let tools = client.request("tools/list", json!({}))["result"]["tools"].take();
    let tools = tools.as_array().unwrap();
    let find = |name: &str| {
        let tool = tools.iter().find(|tool| tool["name"] == name);
        tool.unwrap_or_else(|| panic!("{name} missing"))
    };
    for expected in [
        "describe_synth",
        "set_params",
        "save_patch",
        "create_folder",
        "move_patch",
        "delete_patch",
        "set_sequence",
        "render_preview",
    ] {
        find(expected);
    }

    // No argument may be left without a type: clients guess one (a note list
    // was once declared as strings).
    for tool in tools {
        let schema = tool["inputSchema"].to_string();
        let untyped = schema.contains("\":true") || schema.contains("\"items\":{}");
        assert!(
            !untyped,
            "{} has an untyped argument: {schema}",
            tool["name"]
        );
    }
    let schema = &find("play_note")["inputSchema"];
    let notes = schema["$defs"]["NoteSchema"].to_string();
    let item = &schema["properties"]["notes"]["items"]["$ref"];
    assert!(item.as_str().unwrap().ends_with("NoteSchema"));
    assert!(
        notes.contains("integer") && notes.contains("string"),
        "play_note notes: {notes}"
    );

    let guide = client.resource("synth://guide/sound-design");
    assert!(guide.contains("Berlin-school pluck"));
    let rules = client.resource("synth://guide/semantics");
    assert!(rules.contains("127 semitones"), "{rules}");

    let described = client.call("describe_synth", json!({}));
    assert!(described["semantics"]["version"].is_u64());
    for section in ["lfos", "effects", "sequencers", "init_patch", "modulation"] {
        assert!(
            described["semantics"][section].is_object(),
            "{section} missing"
        );
    }
    let start_here = described["start_here"].as_str().unwrap();
    assert!(start_here.contains("semantics"));
    for kept in [
        "parameters",
        "modulation_sources",
        "modulation_destinations",
        "dedicated_modulation_slots",
        "layer_modes",
        "filter_models",
        "notes",
    ] {
        assert!(!described[kept].is_null(), "{kept} missing");
    }

    let status = client.call("get_status", json!({}));
    let revision = status["revision"].as_str().unwrap();
    assert!(!revision.is_empty());
    let version = greeting["serverInfo"]["version"].as_str().unwrap();
    assert!(version.ends_with(revision), "{version}, {revision}");
    assert_eq!(status["interface_version"], 1);
    assert_eq!(status["reference_matching"], json!(true));
    let listed = status["tools"].as_array().unwrap();
    assert!(listed.contains(&json!("get_status")));
    assert!(status["program"]["name"].is_string(), "{status}");

    for (tool, phrases) in [
        (
            "set_sequence",
            &[
                "half a step",
                "never glide",
                "{} for a rest",
                "stacked voice",
            ][..],
        ),
        (
            "set_gated_sequence",
            &[
                "tracks 2 and 4 only",
                "half a semitone",
                "while a key is held",
            ][..],
        ),
        (
            "render_preview",
            &[
                "whole render as one event",
                "strongest_partials",
                "program_volume",
            ][..],
        ),
        (
            "set_modulation",
            &[
                "63.5 semitones",
                "127 semitones",
                "negative amount inverts",
                "always produce zero",
            ][..],
        ),
        ("init_patch", &["oscillator 2 off"][..]),
        ("set_layer_setup", &["program_volume"][..]),
        ("get_sequence", &["{\"rest\": true}"][..]),
    ] {
        let description = find(tool)["description"].as_str().unwrap();
        for phrase in phrases {
            assert!(
                description.contains(phrase),
                "{tool} description lacks {phrase:?}: {description}"
            );
        }
    }

    let prompt = json!({ "name": "design_sound", "arguments": { "brief": "a deep bass" } });
    let prompt = client.request("prompts/get", prompt);
    let text = &prompt["result"]["messages"][0]["content"]["text"];
    assert!(text.as_str().unwrap().contains("a deep bass"), "{text}");

    let set = client.call(
        "set_params",
        json!({ "params": { "filter_cutoff": 99999 } }),
    );
    assert_eq!(set["clamped"], json!(["filter_cutoff"]));
    let bad = client.answer("set_params", json!({ "params": { "filter_cutof": 1 } }));
    assert!(bad.starts_with("  failed "), "{bad}");
}

#[test]
fn a_rendered_patch_is_matched() {
    let dir = folder_with(json!({}));
    let folder = dir.path().join("hesper");
    with_client(&dir, |client| {
        client.call("set_params", json!({ "params": { "filter_cutoff": 1500 } }));
        let note = json!({ "note": "C2", "start_s": 0.2, "length_s": 1.0 });
        let example = json!({ "notes": [note], "duration_s": 2.0, "save_wav": true });
        let example = client.call("render_preview", example);
        let written = Path::new(example["wav_file"].as_str().unwrap());
        assert_eq!(written.parent(), Some(folder.join("captures").as_path()));
        fs::create_dir(folder.join("references")).unwrap();
        fs::rename(written, folder.join("references/example.wav")).unwrap();
        client.call("init_patch", json!({}));

        let loaded = client.call("load_reference", json!({ "path": "example.wav" }));
        assert_eq!(loaded["reference"], "ref1", "{loaded}");
        assert_eq!(loaded["notes"].as_array().unwrap().len(), 1, "{loaded}");
        assert_eq!(loaded["notes"][0]["note"], "C2", "{loaded}");
        let described = client.call("describe_audio", json!({ "reference": "ref1" }));
        assert!(
            described["note"]["envelope"]["attack_s"].is_number(),
            "{described}"
        );

        client.call("set_params", json!({ "params": { "filter_cutoff": 1500 } }));
        let same = client.call("compare", json!({ "label": "same" }));
        // Not yet 100: the note-off heard in the reference is a little off, which
        // reads as a different sustain.
        assert!(same["score"].as_f64().unwrap() >= 90.0, "{same}");

        client.call("set_params", json!({ "params": { "filter_cutoff": 250 } }));
        let closed = json!({ "label": "closed", "spectrogram": false });
        let dark = client.call("compare", closed);
        assert!(dark["score"].as_f64().unwrap() < 80.0, "{dark}");
        let differences = dark["differences"].as_array().unwrap();
        let words = differences.iter().map(|found| &found["candidate_is"]);
        let darker = [json!("darker"), json!("less_high"), json!("less_mid")];
        assert!(words.take(2).any(|word| darker.contains(word)), "{dark}");
        assert!(dark.to_string().contains("raise filter_cutoff"), "{dark}");
        assert_eq!(dark["best_before"]["attempt"], "try1");

        let between = client.call("list_attempts", json!({ "between": ["try1", "try2"] }));
        assert_eq!(between["changed"][0]["param"], "filter_cutoff", "{between}");

        client.call("apply_attempt", json!({ "attempt": "try1" }));
        let patch = client.call("get_patch", json!({ "layer": "A", "groups": ["filter"] }));
        let cutoff = patch["layers"]["A"]["params"]["filter_cutoff"].as_f64();
        assert!((cutoff.unwrap() - 1500.0).abs() < 1.0, "{patch}");
    });
}

#[test]
fn a_session_from_before_a_restart_is_refused_so_clients_start_again() {
    let dir = folder_with(json!({}));
    let session = with_client(&dir, |client| client.session.clone());
    let request = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let head = with_app(dir.path(), |port| {
        raw_post(port, &[&format!("Mcp-Session-Id: {session}")], &request).0
    });
    // The MCP rules: an unknown session is 404, and the client then initialises again.
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
}

#[test]
fn a_token_is_asked_for() {
    let token = "only-for-this-test";
    let dir = folder_with(json!({ "auth_token": token }));
    let answers = with_app(dir.path(), |port| {
        ["", "Bearer", "Bearer another", &format!("Bearer {token}")].map(|authorization| {
            let header = format!("Authorization: {authorization}");
            raw_post(port, &[&header], &greeting()).0
        })
    });
    // Not printed, since they are about a token.
    let accepted = answers.map(|head| head.starts_with("HTTP/1.1 200"));
    assert_eq!(accepted, [false, false, false, true]);
}

/// So that a web page the user visits cannot reach the server through a name that
/// it points at this computer.
#[test]
fn a_foreign_host_is_refused() {
    let answers = with_app(folder_with(json!({})).path(), |port| {
        let ours = format!("Host: localhost:{port}");
        ["Host: noctum.example.com", &ours].map(|host| raw_post(port, &[host], &greeting()).0)
    });
    assert!(answers[0].starts_with("HTTP/1.1 403"), "{}", answers[0]);
    assert!(answers[1].starts_with("HTTP/1.1 200"), "{}", answers[1]);
}

#[test]
fn a_call_that_waits_ends_when_the_app_closes() {
    let dir = folder_with(json!({}));
    let noctum = Noctum::open(dir.path());
    let port = noctum.port;
    let (body, took) = scope(|threads| {
        let client = threads.spawn(move || Client::connect(port).send("get_patch", json!({})));
        // Long enough for the call to arrive. No frame is drawn, so it waits.
        sleep(Duration::from_millis(500));
        assert!(!client.is_finished());
        let closing = Instant::now();
        noctum.quit();
        (client.join().unwrap(), closing.elapsed())
    });
    assert!(!body.contains("edit_layer"), "{body}");
    assert!(took < Duration::from_secs(4), "{took:?}");
}

/// Runs the app with its files in `dir` while `client` calls its MCP server.
pub fn with_client<T: Send>(dir: &TempDir, client: impl FnOnce(&Client) -> T + Send) -> T {
    with_app(dir.path(), |port| client(&Client::connect(port)))
}

/// Likewise with a client of its own, which gets the port.
fn with_app<T: Send>(dir: &Path, client: impl FnOnce(u16) -> T + Send) -> T {
    let mut noctum = Noctum::open(dir);
    let port = noctum.port;
    let answer = scope(|threads| {
        let client = threads.spawn(move || client(port));
        while !client.is_finished() {
            noctum.frame();
            sleep(Duration::from_millis(1));
        }
        client.join()
    });
    noctum.quit();
    answer.unwrap_or_else(|panic| resume_unwind(panic))
}

/// The app without its window, and the end of the queue to its engine.
struct Noctum {
    port: u16,
    screen: Screen,
    app: App,
    frame: eframe::Frame,
    engine: SynthAudio,
}

impl Noctum {
    fn open(dir: &Path) -> Self {
        OfflinePorts::install();
        let screen = Screen::new(WINDOW, true);
        let cc = eframe::CreationContext::_new_kittest(screen.ctx.clone());
        let settings = load_settings(dir).unwrap();
        let links = EngineLinks::default();
        let engine = links.hesper.rebind();
        let (manager, audio) = AudioManager::offline();
        let port = settings.desktop.mcp.port;
        let audio_side = Audio {
            links,
            manager,
            render: RenderBridge::new(),
            devices: settings.desktop.audio_config(()),
        };
        let app = open_app(&cc, audio_side, settings, None);
        audio.report(AppliedAudioConfig {
            sample_rate: 48_000,
            generation: 1,
            ..Default::default()
        });
        Self {
            port,
            screen,
            app,
            frame: eframe::Frame::_new_kittest(),
            engine,
        }
    }

    /// The part of a frame that a hidden window has too.
    fn frame(&mut self) {
        eframe::App::logic(&mut self.app, &self.screen.ctx, &mut self.frame);
        self.engine.take_commands();
    }

    fn quit(mut self) {
        eframe::App::on_exit(&mut self.app);
    }
}

/// An MCP client that has completed the handshake.
pub struct Client {
    port: u16,
    session: String,
    /// The answer to `initialize`.
    greeting: Value,
    next_id: AtomicU32,
}

impl Client {
    pub fn connect(port: u16) -> Self {
        let (headers, greeting) = post(port, None, &greeting());
        let session = header(&headers, "mcp-session-id").expect("session id");
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let (head, _) = raw_post(port, &[&format!("Mcp-Session-Id: {session}")], &ready);
        assert!(head.starts_with("HTTP/1.1 202"), "{head}");
        Self {
            port,
            session,
            greeting,
            next_id: AtomicU32::new(2),
        }
    }

    /// Calls a tool whose answer may not come, and returns what did.
    pub fn send(&self, tool: &str, arguments: Value) -> String {
        let session = format!("Mcp-Session-Id: {}", self.session);
        let call = json!({
            "jsonrpc": "2.0", "id": 0, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        });
        raw_post(self.port, &[&session], &call).1
    }

    /// The whole answer, an error included.
    pub fn request(&self, method: &str, params: Value) -> Value {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let request = json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params
        });
        post(self.port, Some(&self.session), &request).1
    }

    /// Calls a tool that is expected to succeed and returns its JSON.
    pub fn call(&self, tool: &str, arguments: Value) -> Value {
        let arguments = json!({ "name": tool, "arguments": arguments });
        let answer = self.request("tools/call", arguments);
        let result = &answer["result"];
        assert_ne!(result["isError"], json!(true), "{tool}: {answer}");
        let text = result["content"][0]["text"].as_str().expect("text content");
        serde_json::from_str(text).expect("JSON content")
    }

    pub fn resource(&self, uri: &str) -> String {
        let answer = self.request("resources/read", json!({ "uri": uri }));
        let text = &answer["result"]["contents"][0]["text"];
        text.as_str().unwrap().to_owned()
    }

    /// What a tool says, as one line for each part. `resources/read` and
    /// `prompts/get` are called like one.
    pub fn answer(&self, tool: &str, arguments: Value) -> String {
        let answer = if tool.contains('/') {
            self.request(tool, arguments)
        } else {
            self.request(
                "tools/call",
                json!({ "name": tool, "arguments": arguments }),
            )
        };
        if let Some(error) = answer.get("error") {
            return format!("  refused {error}");
        }
        let result = &answer["result"];
        let Some(content) = result["content"].as_array() else {
            return format!("  {result}");
        };
        let mut lines = Vec::new();
        for part in content {
            let failed = if result["isError"] == json!(true) {
                "failed "
            } else {
                ""
            };
            match part["text"].as_str() {
                Some(text) => lines.push(format!("  {failed}{text}")),
                None => {
                    // Not its size: a build of the whole workspace compresses otherwise.
                    let data = part["data"].as_str().unwrap_or_default();
                    assert!(!data.is_empty(), "an empty image");
                    lines.push(format!("  {}", part["mimeType"]));
                }
            }
        }
        if let Some(object) = result.get("structuredContent") {
            // The same as the text.
            let text = content[0]["text"].as_str().unwrap();
            assert_eq!(&serde_json::from_str::<Value>(text).unwrap(), object);
        }
        lines.join("\n")
    }
}

/// The first message of a client.
fn greeting() -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1" }
        }
    })
}

fn post(port: u16, session: Option<&str>, body: &Value) -> (String, Value) {
    let session_header = session.map(|id| format!("Mcp-Session-Id: {id}"));
    let headers: Vec<&str> = session_header.iter().map(String::as_str).collect();
    let (head, payload) = raw_post(port, &headers, body);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{payload}");
    let json_text = payload
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(str::trim)
        .find(|data| data.starts_with('{'))
        .map_or(payload.trim().to_owned(), str::to_owned);
    (head, serde_json::from_str(&json_text).unwrap())
}

/// Minimal HTTP/1.1 POST; returns the status line plus headers, and the body.
/// The `Host` is this computer and the version one with sessions, unless
/// `extra_headers` have them.
pub fn raw_post(port: u16, extra_headers: &[&str], body: &Value) -> (String, String) {
    let body = body.to_string();
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\n\
         Connection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !extra_headers.iter().any(|line| line.starts_with("Host:")) {
        request.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    if !extra_headers.iter().any(|line| line.starts_with("MCP-")) {
        request.push_str("MCP-Protocol-Version: 2025-06-18\r\n");
    }
    for header in extra_headers {
        request.push_str(header);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request.push_str(&body);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(READ_TIMEOUT)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let mut chunk = [0u8; 65_536];
    // Streamed answers stay open after the reply; stop once a whole message arrived.
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                panic!(
                    "no complete reply within {READ_TIMEOUT:?}; got so far: {}",
                    String::from_utf8_lossy(&response)
                )
            }
            Err(_) => break,
            Ok(read) => {
                response.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&response).into_owned();
                let Some((head, rest)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                if !head.starts_with("HTTP/1.1 200") {
                    break;
                }
                let body = decode_body(head, rest);
                let complete = if head.to_ascii_lowercase().contains("text/event-stream") {
                    body.lines()
                        .any(|line| line.starts_with("data:") && line.contains("\"jsonrpc\""))
                        && body.contains("}\n\n")
                } else {
                    serde_json::from_str::<Value>(body.trim()).is_ok()
                };
                if complete {
                    break;
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&response).into_owned();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    (head.to_owned(), decode_body(head, rest))
}

/// Undoes chunked transfer encoding of a (possibly partial) body.
fn decode_body(head: &str, rest: &str) -> String {
    if !head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        return rest.to_owned();
    }
    let mut body = String::new();
    let mut remaining = rest;
    while let Some((size_line, after)) = remaining.split_once("\r\n") {
        let Ok(size) = usize::from_str_radix(size_line.trim(), 16) else {
            break;
        };
        if size == 0 || after.len() < size {
            body.push_str(&after[..after.len().min(size)]);
            break;
        }
        body.push_str(&after[..size]);
        remaining = after[size..].strip_prefix("\r\n").unwrap_or(&after[size..]);
    }
    body
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}

/// A folder with settings for a server on a free port, and with `extra` ones, in
/// the file where older builds had them.
pub fn folder_with(extra: Value) -> TempDir {
    let mut mcp = json!({ "enabled": true, "port": free_port() });
    for (name, value) in extra.as_object().unwrap() {
        mcp[name] = value.clone();
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("hesper");
    fs::create_dir(&folder).unwrap();
    let config = json!({
        "settings": { "filter_oversampling": "off", "render_threads": 1, "mcp": mcp }
    });
    fs::write(folder.join("config.json"), config.to_string()).unwrap();
    dir
}

pub fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// The history, with who changed what, and the library as the calls left it, in the
/// folder of an instrument.
pub fn saved_in(folder: &Path) -> String {
    let history = fs::read_to_string(folder.join("history.json")).unwrap();
    let history: Value = serde_json::from_str(&history).unwrap();
    let mut log = "history\n".to_owned();
    for entry in history["entries"].as_array().unwrap() {
        log += &format!(
            "  {} {} {}\n",
            entry["source"], entry["label"], entry["loaded_name"]
        );
    }
    let mut folders = vec![folder.join("patches")];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    log += "library\n";
    for path in files {
        log += &format!("  {}\n", path.strip_prefix(folder).unwrap().display());
    }
    log
}

/// The revision the app was built from changes with every commit.
pub fn without_revision(text: &str) -> String {
    let mut text = text.to_owned();
    for before in ["\"0.1.0+", "\"revision\":\""] {
        while let Some((_, rest)) = text.split_once(before)
            && let Some((revision, _)) = rest.split_once('"')
            && revision != "{revision}"
        {
            let shown = format!("{before}{revision}");
            text = text.replace(&shown, &format!("{before}{{revision}}"));
        }
    }
    text
}

pub fn compare_with_record(name: &str, text: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    if let Err(difference) = layout_record::compare(&dir, name, text)
        && !fs::read_to_string(dir.join(name)).is_ok_and(|recorded| same_record(&recorded, text))
    {
        panic!("{difference}");
    }
}

/// Whether two records differ at most in the last of the five digits that
/// measurements are rounded to, which x86 and ARM do not always agree on.
fn same_record(recorded: &str, drawn: &str) -> bool {
    let tokens = |text| str::split_inclusive(text, ['[', ']', '{', '}', ',', ':', ' ', '"', '\n']);
    tokens(recorded).count() == tokens(drawn).count()
        && tokens(recorded)
            .zip(tokens(drawn))
            .all(|(recorded, drawn)| recorded == drawn || same_measurement(recorded, drawn))
}

/// Tokens with what ends them. Only decimals of five digits or more may differ.
fn same_measurement(recorded: &str, drawn: &str) -> bool {
    let split = |token: &str| {
        let end = token.find(|c: char| !"0123456789.+-e".contains(c));
        let (number, rest) = token.split_at(end.unwrap_or(token.len()));
        let mantissa = number.split('e').next().unwrap_or_default();
        let digits = mantissa
            .trim_start_matches(['-', '0', '.'])
            .replace('.', "")
            .len();
        let value = number.contains('.').then(|| number.parse::<f64>().ok());
        (value.flatten(), digits, rest.to_owned())
    };
    let (Some(a), a_digits, a_rest) = split(recorded) else {
        return false;
    };
    let (Some(b), b_digits, b_rest) = split(drawn) else {
        return false;
    };
    let last_digit = 10f64.powf(a.abs().max(b.abs()).log10().floor() - 4.0);
    a_rest == b_rest && a_digits.max(b_digits) >= 5 && (a - b).abs() < 1.5 * last_digit
}

#[test]
fn records_may_differ_only_in_the_last_digit_of_a_measurement() {
    assert!(same_record("{\"a\":0.23047}", "{\"a\":0.23048}"));
    assert!(same_record("[0.2305,-12.279]", "[0.23049,-12.28]"));
    for (recorded, drawn) in [
        ("0.23047", "0.23049"),
        ("0.2", "0.3"),
        ("48000", "48001"),
        ("{\"a\":0.23047}", "{\"b\":0.23047}"),
        ("0.23047,1", "0.23047]1"),
        ("0.23047", "0.23047 1"),
    ] {
        assert!(!same_record(recorded, drawn), "{recorded} {drawn}");
    }
}
