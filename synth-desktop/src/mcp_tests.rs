//! The MCP server in the whole app: a client on a thread of its own calls it over
//! HTTP, while the test draws the frames that answer it. Compared with records in
//! `mcp_records/`, which are written as those of
//! [`synth_desktop_core::layout_record`] are.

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

use synth_desktop_core::{
    audio::{AppliedAudioConfig, AudioManager},
    layout_record::{self, Screen},
    midi::offline::OfflinePorts,
    render::RenderBridge,
};
use synth_desktop_prophet_rev2::SynthEngineAudio;

use crate::{app::App, engine::EngineLinks, load_settings, open_app};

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
const CALLS: &str = include_str!("mcp_records/calls.txt");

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
    compare("told.json", &(without_revision(&text) + "\n"));
}

#[test]
fn every_tool_answers_as_before() {
    let dir = folder_with(json!({}));
    for path in [
        "Mine.json",
        "Users/Pad.json",
        "Factory/Prophet-Rev2/Bank 1/F1-001-Pad.json",
    ] {
        let path = dir.path().join("prophet-rev2/patches").join(path);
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
    log += &saved_in(dir.path());
    let log = log.replace(&dir.path().display().to_string(), "{folder}");
    compare("answers.txt", &without_revision(&log));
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
        let client = threads.spawn(move || {
            let client = Client::connect(port);
            let session = format!("Mcp-Session-Id: {}", client.session);
            let call = json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": "get_patch", "arguments": {} }
            });
            raw_post(port, &[&session], &call).1
        });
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
    engine: SynthEngineAudio,
}

impl Noctum {
    fn open(dir: &Path) -> Self {
        OfflinePorts::install();
        let screen = Screen::new(WINDOW, true);
        let cc = eframe::CreationContext::_new_kittest(screen.ctx.clone());
        let (config, desktop) = load_settings(dir).unwrap();
        let links = EngineLinks::default();
        let engine = links.rev2.rebind();
        let (manager, audio) = AudioManager::offline();
        let port = desktop.mcp.port;
        let render = RenderBridge::new();
        let app = open_app(&cc, links, manager, render, config, desktop, None);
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
    fn connect(port: u16) -> Self {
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

    /// The whole answer, an error included.
    fn request(&self, method: &str, params: Value) -> Value {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let request = json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params
        });
        post(self.port, Some(&self.session), &request).1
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
                    let length = part["data"].as_str().map(str::len);
                    lines.push(format!("  {} {length:?}", part["mimeType"]));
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
/// The `Host` is this computer unless `extra_headers` have one.
fn raw_post(port: u16, extra_headers: &[&str], body: &Value) -> (String, String) {
    let body = body.to_string();
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\n\
         Connection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !extra_headers.iter().any(|line| line.starts_with("Host:")) {
        request.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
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
    let folder = dir.path().join("prophet-rev2");
    fs::create_dir(&folder).unwrap();
    let config = json!({
        "settings": { "filter_oversampling": "off", "render_threads": 1, "mcp": mcp }
    });
    fs::write(folder.join("config.json"), config.to_string()).unwrap();
    dir
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// The history, with who changed what, and the library as the calls left it.
fn saved_in(root: &Path) -> String {
    let folder = root.join("prophet-rev2");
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
        log += &format!("  {}\n", path.strip_prefix(&folder).unwrap().display());
    }
    log
}

/// The revision the app was built from changes with every commit.
fn without_revision(text: &str) -> String {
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

fn compare(name: &str, text: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    if let Err(difference) = layout_record::compare(&dir, name, text) {
        panic!("{difference}");
    }
}
