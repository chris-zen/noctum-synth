//! MCP clients of the whole app while one instrument or the other is selected: what
//! each tool does to Chimera, that it never touches the instrument that is not
//! selected, and what clients hear of a switch.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    thread::{self, sleep},
    time::Duration,
};

use serde_json::{Value, json};

use synth_chimera::Patch;

use crate::{
    app_tests::{AUDIBLE, Noctum},
    instrument::{
        Instrument,
        InstrumentKind::{self, Chimera, Rev2},
    },
    mcp_tests::{
        CALLS, Client, compare_with_record, folder_with, raw_post, saved_in, without_revision,
    },
};

const CHIMERA_CALLS: &str = include_str!("mcp_records/chimera_calls.txt");
const USER_SELECTED_CHIMERA: &str = "The user selected Chimera. Call describe_synth";

#[test]
fn every_tool_answers_for_chimera_or_says_what_it_lacks() {
    let dir = folder_with(json!({}));
    let users = dir.path().join("chimera/patches/Users.chimera");
    fs::create_dir_all(users.parent().unwrap()).unwrap();
    fs::write(users, "{}").unwrap();
    let mut app = Noctum::open(dir);
    app.switch(Chimera);
    let client = app.serve(Client::connect);
    let tools = app.serve(|_| client.request("tools/list", json!({})));
    let called: BTreeSet<&str> = calls(CHIMERA_CALLS).map(|(tool, _)| tool).collect();
    for tool in tools["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        assert!(called.contains(name), "{name} is not called");
    }

    let mut log = app.serve(|_| call_all(&client, CHIMERA_CALLS));
    let dir = app.quit();
    log += &saved_in(&dir.path().join("chimera"));
    let log = log.replace(&dir.path().display().to_string(), "{folder}");
    compare_with_record("chimera_answers.txt", &without_revision(&log));
}

/// Its patch, buffers, attempts, history and files.
#[test]
fn no_tool_touches_the_instrument_that_is_not_selected() {
    for (used, other, calls) in [(Chimera, Rev2, CHIMERA_CALLS), (Rev2, Chimera, CALLS)] {
        let mut app = Noctum::open(folder_with(json!({})));
        let client = app.serve(Client::connect);
        if app.app.instrument.selected() != other {
            app.switch(other);
        }
        let own = if other == Rev2 {
            json!({ "filter_cutoff": 500 })
        } else {
            json!({ "exciter_colour": 0.3 })
        };
        app.serve(|_| {
            client.call("describe_synth", json!({ "groups": [] }));
            client.call("new_buffer", json!({ "from": "init" }));
            client.call("set_params", json!({ "params": own }));
            client.call("render_preview", json!({ "save_wav": true }));
        });
        let before = whole_state(&mut app, &client, other);

        // Leaving it saves it.
        app.switch(used);
        let files = files_of(&app, other);
        app.serve(|_| {
            client.call("describe_synth", json!({ "groups": [] }));
            call_all(&client, calls);
        });
        app.logic();
        let files_after = files_of(&app, other);
        assert!(files.keys().eq(files_after.keys()), "{used:?}");
        for (path, contents) in &files {
            assert!(files_after[path] == *contents, "{used:?}: {path:?}");
        }
        app.switch(other);
        // The app's, whichever instrument is selected.
        app.app.host.master_volume = 1.0;
        app.serve(|_| client.call("get_status", json!({})));
        let after = whole_state(&mut app, &client, other);
        // One by one, for a message that can be read.
        assert_eq!(after.answers, before.answers, "{used:?}");
        assert_eq!(after.texts, before.texts, "{used:?}");
    }
}

#[test]
fn a_client_hears_once_that_the_user_selected_another_instrument() {
    let mut app = Noctum::open(folder_with(json!({})));
    let client = app.serve(Client::connect);
    let set = json!({ "params": { "filter_cutoff": 500 } });
    app.serve(|_| client.call("set_params", set.clone()));

    app.switch(Chimera);
    let chimera = chimera_patch(&app);
    let newer = app.serve(Client::connect);
    app.serve(|_| {
        // For one that connects now there was no switch.
        client_works(&newer);
        let refused = client.answer("init_patch", json!({}));
        assert!(refused.starts_with(&format!("  failed {USER_SELECTED_CHIMERA}")));
        // Now it is up to the client, which has been told.
        let unknown = client.answer("set_params", set.clone());
        assert!(unknown.contains("filter_cutoff"), "{unknown}");
        client_works(&client);
        client_works(&newer);
    });
    assert_eq!(chimera_patch(&app), chimera);

    // These tell it themselves.
    app.switch(Rev2);
    app.serve(|_| {
        let status = client.call("get_status", json!({}));
        assert_eq!(status["instrument"], "Prophet Rev2");
        assert_eq!(status["other_instruments"], json!(["Chimera"]));
        client_works(&client);
        // An error that tells nothing does not count.
        let refused = newer.answer("describe_synth", json!({ "groups": ["exciter"] }));
        assert!(refused.contains("oscillator"), "{refused}");
        let refused = newer.answer("get_patch", json!({}));
        assert!(
            refused.contains("The user selected Prophet Rev2"),
            "{refused}"
        );
        client_works(&newer);
    });
}

/// The MCP version of 2026-07-28 has no sessions: each call is a connection.
#[test]
fn a_client_without_a_session_hears_of_a_switch_once_too() {
    let mut app = Noctum::open(folder_with(json!({})));
    let get = |port, name: &str| {
        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {
                "name": "get_patch", "arguments": { "groups": [] },
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": { "name": name, "version": "1" },
                    "io.modelcontextprotocol/clientCapabilities": {},
                }
            }
        });
        let headers = [
            "MCP-Protocol-Version: 2026-07-28",
            "Mcp-Method: tools/call",
            "Mcp-Name: get_patch",
        ];
        let (head, body) = raw_post(port, &headers, &call);
        assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");
        body.contains(USER_SELECTED_CHIMERA)
    };
    let refused = app.serve(|port| [get(port, "one"), get(port, "two")]);
    assert_eq!(refused, [false, false]);
    app.switch(Chimera);
    let refused = app.serve(|port| {
        [
            get(port, "one"),
            get(port, "one"),
            get(port, "two"),
            get(port, "three"),
        ]
    });
    assert_eq!(refused, [true, false, true, false]);
}

#[test]
fn a_client_selects_an_instrument_and_works_on_it() {
    let mut app = Noctum::open(folder_with(json!({})));
    let client = app.serve(Client::connect);
    let other = app.serve(Client::connect);
    app.serve(|_| {
        let answer = client.answer("select_instrument", json!({ "instrument": "chimera" }));
        let start = r#"  {"instrument":"Chimera","other_instruments":["Prophet Rev2"],"#;
        assert!(answer.starts_with(start), "{answer}");
        // No refusal for who asked for it, but for the other.
        let patch = client.call("get_patch", json!({}));
        assert!(patch["params"]["exciter_colour"].is_number(), "{patch}");
        let refused = other.answer("get_patch", json!({}));
        assert!(refused.contains(USER_SELECTED_CHIMERA), "{refused}");

        let described = client.call("describe_synth", json!({}));
        assert!(described["parameters"]["resonator"].is_array());
        assert_eq!(described["semantics"]["version"], 1);
        for (uri, part) in [
            (
                "synth://guide/semantics",
                "# What the parameters of Chimera do",
            ),
            ("synth://guide/sound-design", "# Making sounds on Chimera"),
            ("synth://parameters", "exciter_colour"),
            ("synth://patch/current", "exciter_colour"),
        ] {
            assert!(client.resource(uri).contains(part), "{uri}");
        }
    });
    // It really plays.
    let peak = app.serve_and_play(|_| {
        client.call("play_note", json!({ "notes": ["C2"], "duration_ms": 100 }));
    });
    assert!(peak > AUDIBLE, "{peak}");
    assert_eq!(app.app.instrument.selected(), Chimera);

    // Nothing starts again for the one that is selected.
    app.serve(|_| client.call("select_instrument", json!({ "instrument": "Chimera" })));
    app.serve(|_| client.call("select_instrument", json!({ "instrument": "rev2" })));
    assert_eq!(app.app.instrument.selected(), Rev2);
}

#[test]
fn a_client_hears_why_an_instrument_does_not_start() {
    let mut app = Noctum::open(folder_with(json!({})));
    let client = app.serve(Client::connect);
    let select = |client: &Client| {
        let chimera = json!({ "instrument": "Chimera" });
        client.answer("select_instrument", chimera)
    };
    app.session_error = Some("no memory".to_owned());
    let answer = app.serve(|_| select(&client));
    assert_eq!(
        answer,
        "  failed Chimera could not start: no memory. Prophet Rev2 is selected again and plays."
    );
    assert_eq!(app.app.instrument.selected(), Rev2);
    app.serve(|_| client.call("set_params", json!({ "params": { "filter_cutoff": 500 } })));

    app.no_device = true;
    let answer = app.serve(|_| select(&client));
    let selected = "Chimera is selected, and plays once there is an audio device.";
    assert_eq!(
        answer,
        format!("  failed Chimera could not start: no device. {selected}")
    );
    let answer = app.serve(|_| select(&client));
    assert_eq!(answer, format!("  failed {selected}"));
}

/// The window is drawn on while the audio starts, and calls wait for it.
#[test]
fn calls_during_a_switch_wait_for_the_engine() {
    let mut app = Noctum::open(folder_with(json!({})));
    let client = app.serve(Client::connect);
    app.choose(Chimera);
    let mut frames = 0;
    let set = json!({ "params": { "exciter_colour": 0.25 } });
    let answer = thread::scope(|threads| {
        let call = threads.spawn(|| {
            client.call("describe_synth", json!({ "groups": [] }));
            client.call("set_params", set)
        });
        while !call.is_finished() {
            app.logic();
            sleep(Duration::from_millis(1));
            frames += 1;
            if frames == 200 {
                assert!(!call.is_finished());
                app.start_requested_session();
            }
        }
        call.join().unwrap()
    });
    assert_eq!(answer["applied"]["exciter_colour"], 0.25);
    assert!(frames >= 200);
}

#[test]
fn buffers_references_and_attempts_come_back_with_their_instrument() {
    let mut app = Noctum::open(folder_with(json!({})));
    let client = app.serve(Client::connect);
    for (kind, params) in [
        (Rev2, json!({ "filter_cutoff": 500 })),
        (Chimera, json!({ "exciter_colour": 0.25 })),
    ] {
        if app.app.instrument.selected() != kind {
            app.switch(kind);
        }
        let folder = app.folder().join(kind.info().folder);
        app.serve(|_| {
            client.call("describe_synth", json!({ "groups": [] }));
            assert_eq!(client.call("new_buffer", json!({}))["buffer"], "buf1");
            let edit = json!({ "params": params, "buffer": "buf1" });
            client.call("set_params", edit);
            let note = json!({ "note": "C2", "start_s": 0.2, "length_s": 1.0 });
            let render = json!({ "notes": [note], "duration_s": 2.0, "save_wav": true });
            let render = client.call("render_preview", render);
            let written = Path::new(render["wav_file"].as_str().unwrap());
            assert_eq!(written.parent(), Some(folder.join("captures").as_path()));
            fs::create_dir(folder.join("references")).unwrap();
            fs::rename(written, folder.join("references/example.wav")).unwrap();
            let loaded = client.call("load_reference", json!({ "path": "example.wav" }));
            assert_eq!(loaded["reference"], "ref1");
            for source in ["current", "buf1"] {
                let compare = json!({ "source": source, "label": source, "spectrogram": false });
                client.call("compare", compare);
            }
        });
    }

    for (kind, param, value) in [
        (Rev2, "filter_cutoff", 500.0),
        (Chimera, "exciter_colour", 0.25),
    ] {
        app.switch(kind);
        app.serve(|_| {
            client.call("get_status", json!({}));
            let between = json!({ "between": ["try1", "try2"] });
            let between = client.call("list_attempts", between);
            assert_eq!(between["changed"][0]["param"], param, "{between}");
            client.call("apply_attempt", json!({ "attempt": "try2" }));
            for from in [json!({}), json!({ "buffer": "buf1" })] {
                let patch = client.call("get_patch", from).to_string();
                let expected = format!("{}:{}", json!(param), json!(value));
                assert!(patch.contains(&expected), "{expected}: {patch}");
            }
        });
    }
}

#[test]
fn an_edit_of_chimera_is_undone_and_saved_as_one_of_the_panel() {
    let mut app = Noctum::open(folder_with(json!({})));
    app.switch(Chimera);
    let client = app.serve(Client::connect);
    let init = chimera_patch(&app);
    app.serve(|_| {
        client.call("set_params", json!({ "params": { "play_legato": true } }));
        client.call("save_patch", json!({ "name": "Legato" }));
        client.call("init_patch", json!({}));
    });
    assert_eq!(chimera_patch(&app), init);
    app.serve(|_| client.call("load_patch", json!({ "name": "Legato" })));
    assert!(chimera_patch(&app).play.legato);

    // As the user undoes it: the patch that was loaded, then the one before Init.
    for _ in 0..2 {
        let (instrument, host) = (&mut app.app.instrument, &app.app.host);
        instrument.undo(host);
    }
    assert!(chimera_patch(&app).play.legato);
}

/// What `client` and the user see of the selected instrument.
struct WholeState {
    answers: Vec<String>,
    texts: Vec<String>,
}

fn whole_state(app: &mut Noctum, client: &Client, kind: InstrumentKind) -> WholeState {
    assert_eq!(app.app.instrument.selected(), kind);
    let answers = app.serve(|_| {
        [
            ("get_patch", json!({})),
            ("get_modulation", json!({})),
            ("get_sequence", json!({})),
            ("get_patch", json!({ "buffer": "buf1" })),
            ("get_patch", json!({ "buffer": "buf2" })),
            ("list_attempts", json!({})),
            ("list_patches", json!({})),
        ]
        .map(|(tool, arguments)| client.answer(tool, arguments))
        .to_vec()
    });
    app.settle();
    WholeState {
        answers,
        texts: app.texts(),
    }
}

fn files_of(app: &Noctum, kind: InstrumentKind) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut folders = vec![app.folder().join(kind.info().folder)];
    let mut files = BTreeMap::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let contents = fs::read(&path).unwrap();
                files.insert(path, contents);
            }
        }
    }
    files
}

fn chimera_patch(app: &Noctum) -> Patch {
    let Instrument::Chimera(chimera) = &*app.app.instrument else {
        panic!("Chimera is not selected");
    };
    chimera.patch()
}

fn client_works(client: &Client) {
    client.call("get_patch", json!({}));
}

fn calls(text: &str) -> impl Iterator<Item = (&str, Value)> {
    text.lines().map(|line| {
        let (tool, arguments) = line.split_once(' ').unwrap();
        (tool, serde_json::from_str(arguments).unwrap())
    })
}

fn call_all(client: &Client, text: &str) -> String {
    calls(text)
        .map(|(tool, arguments)| {
            let asked = format!("> {tool} {arguments}\n");
            format!("{asked}{}\n", client.answer(tool, arguments))
        })
        .collect()
}
