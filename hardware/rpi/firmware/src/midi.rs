use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use noctum_core::midi::MidiChannel;
use noctum_core::midi::nrpn::ParamSend;
use noctum_hesper::instrument::{
    ControlMessage, GlobalParam, LayerId, MultiMode, TransportCommand, midi as rev2,
};
use noctum_protocol::format::instrument as ids;
use noctum_protocol::link::{Change, Server};
use noctum_selkie::{ParamId, midi::param_messages};
use wmidi::MidiMessage;

use noctum::{
    instrument::{self, InstrumentKind},
    programs::Programs,
    remote::Remote,
    selkie,
    settings::midi,
};
use noctum_hesper_panel::ui::nav::Input;

use noctum::{
    screen::mirror::{self, PICTURE},
    settings::host,
};

use crate::{
    AudioCommand, Loaded, RUNNING, UI,
    link::{self, MiniDevice},
};
use std::sync::atomic::Ordering;

/// How long to wait before looking for a port again.
const RETRY: Duration = Duration::from_millis(500);
const ANSWER_GAP: Duration = Duration::from_millis(2);
const TELL_EVERY: Duration = Duration::from_millis(20);
/// The most that is read ahead of what is handled.
const READ_AHEAD: usize = 16 * 1024;

/// What is remembered from one message to the next.
struct Reader {
    decoder: rev2::ControllerDecoder,
    /// The banks chosen by Bank Select.
    changes: rev2::ProgramChanges,
    /// Selkie's own reader, and what its clock is timed from.
    selkie: selkie::midi::Reader,
    started: Instant,
    /// The link to a host, and Selkie's programs for it.
    link: Server,
    selkie_programs: selkie::Programs,
    /// Where answers go, if the port can be written.
    output: Option<std::fs::File>,
    /// What the panel changes, for a host that asked to be told.
    panel_changes: Option<mpsc::Receiver<link::Told>>,
    /// Changes not yet told, one for each value, and when the last went.
    told: Vec<link::Told>,
    told_at: Instant,
    /// The panel's inputs, for a host that uses it, and its screen on the way
    /// there.
    panel: Option<mpsc::Sender<Input>>,
    screen: mirror::Sender,
    mirrored: bool,
}

impl Reader {
    fn new(bank: u8, selkie: selkie::Programs) -> Self {
        Self {
            decoder: rev2::ControllerDecoder::default(),
            changes: rev2::ProgramChanges::new(bank),
            selkie: selkie::midi::Reader::new(selkie.clone()),
            started: Instant::now(),
            link: Server::new(0),
            selkie_programs: selkie,
            output: None,
            panel_changes: None,
            told: Vec::new(),
            told_at: Instant::now(),
            panel: None,
            screen: mirror::Sender::default(),
            mirrored: false,
        }
    }
}

/// Noctum Remote on its way to the front panel.
pub struct RemoteLink {
    remote: Remote,
    inputs: mpsc::Sender<Input>,
    /// Whether the first message has been reported.
    heard: bool,
}

impl RemoteLink {
    pub fn new(inputs: mpsc::Sender<Input>) -> Self {
        Self {
            remote: Remote::default(),
            inputs,
            heard: false,
        }
    }

    /// Takes a message if it is the remote's: a control change of the protocol,
    /// on the channel the remote is on, or on any if it is on all of them.
    fn take(&mut self, message: &MidiMessage<'_>) -> bool {
        let MidiMessage::ControlChange(channel, controller, value) = message else {
            return false;
        };
        let controller = u8::from(*controller);
        let on_channel = midi::remote_channel().is_none_or(|own| own == channel.index());
        if !on_channel || !noctum::remote::is_remote(controller) {
            return false;
        }
        if !self.heard {
            self.heard = true;
            eprintln!(
                "noctum: remote heard CC {controller} on channel {}",
                channel.number()
            );
        }
        let inputs = &self.inputs;
        self.remote
            .control_change(controller, u8::from(*value), Instant::now(), |input| {
                let _ = inputs.send(input);
            })
    }

    /// Sends the long press when its time has come.
    fn tick(&mut self) {
        let inputs = &self.inputs;
        self.remote.tick(Instant::now(), |input| {
            let _ = inputs.send(input);
        });
    }

    /// Lets go of what is pushed.
    fn release_all(&mut self) {
        let inputs = &self.inputs;
        self.remote.release_all(|input| {
            let _ = inputs.send(input);
        });
    }
}

/// Listens for Noctum Remote on a port of its own, when the settings give it
/// one other than the synth's. The synth's thread reads the remote's messages
/// from its port otherwise.
pub fn run_remote_loop(inputs: mpsc::Sender<Input>) {
    let mut link = RemoteLink::new(inputs);
    while RUNNING.load(Ordering::Relaxed) {
        let generation = midi::remote_generation();
        let Some(port) = midi::remote_own_port(&midi::ports()) else {
            thread::sleep(RETRY);
            continue;
        };
        let Ok(mut file) = open_port(&port.path) else {
            thread::sleep(RETRY);
            continue;
        };
        eprintln!(
            "noctum: remote on MIDI {} ({})",
            port.label,
            port.path.display()
        );
        let mut buf = [0u8; 128];
        let mut pending = Vec::with_capacity(64);
        while RUNNING.load(Ordering::Relaxed) && midi::remote_generation() == generation {
            match read_some(&mut file, &mut buf) {
                Ok(0) => {}
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    drain_remote(&mut pending, &mut link);
                }
                Err(error) => {
                    eprintln!("noctum: remote MIDI {} stopped: {error}", port.label);
                    break;
                }
            }
            link.tick();
        }
        link.release_all();
    }
}

/// Reads what the port has; 0 after waiting a moment when it has nothing.
fn read_some(file: &mut std::fs::File, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match file.read(buf) {
            Ok(0) => thread::sleep(Duration::from_millis(5)),
            Ok(n) => return Ok(n),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
        return Ok(0);
    }
}

/// Takes the remote's messages out of what was read; everything else is not
/// for this port's reader.
fn drain_remote(pending: &mut Vec<u8>, link: &mut RemoteLink) {
    while !pending.is_empty() {
        match MidiMessage::try_from(pending.as_slice()) {
            Ok(message) => {
                let used = message.bytes_size();
                link.take(&message);
                pending.drain(..used);
            }
            Err(wmidi::FromBytesError::NotEnoughBytes | wmidi::FromBytesError::NoBytes) => break,
            Err(_) => {
                pending.remove(0);
            }
        }
    }
}

/// Listens to a MIDI port for as long as the synth runs. The port is the one
/// the settings choose, or `device_override` (`NOCTUM_MIDI_DEVICE`) when given;
/// a port that goes away, or another one chosen, is followed without a restart.
/// `remote` is the front panel's, for Noctum Remote on this port. Programs
/// sent as dumps are stored in `programs`, and Program Change loads from them,
/// or from `selkie` while Selkie plays. Only the instrument chosen is sent
/// anything.
pub fn run_midi_loop(
    device_override: Option<&str>,
    tx: mpsc::SyncSender<AudioCommand>,
    mut remote: Option<RemoteLink>,
    programs: &Programs,
    selkie: selkie::Programs,
    changes: mpsc::Receiver<link::Told>,
) -> io::Result<()> {
    let fixed = device_override
        .filter(|device| !device.is_empty())
        .map(PathBuf::from);
    let mut last_failure = None;
    let mut reader = Reader::new(programs.last_bank(), selkie);
    reader.panel_changes = Some(changes);
    reader.panel = remote.as_ref().map(|remote| remote.inputs.clone());
    while RUNNING.load(Ordering::Relaxed) {
        let generation = midi::generation();
        let Some((path, label)) = next_port(fixed.as_deref()) else {
            UI.set_midi_connected(false);
            thread::sleep(RETRY);
            continue;
        };
        let file = match open_port(&path) {
            Ok(file) => file,
            Err(error) => {
                if last_failure.as_ref() != Some(&path) {
                    eprintln!("noctum: cannot open MIDI {}: {error}", path.display());
                    last_failure = Some(path);
                }
                UI.set_midi_connected(false);
                thread::sleep(RETRY);
                continue;
            }
        };
        last_failure = None;
        eprintln!("noctum: opening MIDI {label} ({})", path.display());
        UI.set_midi_connected(true);
        midi::set_open_port(Some(label.clone()));
        // The banks chosen outlast a port, a half-received NRPN does not.
        reader.decoder = rev2::ControllerDecoder::default();
        reader.output = match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
        {
            Ok(output) => Some(output),
            Err(error) => {
                eprintln!("noctum: MIDI {label} cannot be answered: {error}");
                None
            }
        };
        if let Err(error) = listen(
            file,
            generation,
            &mut reader,
            &tx,
            remote.as_mut(),
            programs,
        ) {
            eprintln!("noctum: MIDI {label} stopped: {error}");
        }
        midi::set_open_port(None);
        if let Some(link) = remote.as_mut() {
            link.release_all();
        }
        UI.set_midi_connected(false);
    }
    Ok(())
}

/// The port to open now and what to call it.
fn next_port(fixed: Option<&Path>) -> Option<(PathBuf, String)> {
    if let Some(path) = fixed {
        return Some((path.to_path_buf(), path.display().to_string()));
    }
    let ports = midi::ports();
    let chosen = midi::selected_port();
    midi::pick(&ports, chosen.as_deref()).map(|port| (port.path.clone(), port.label.clone()))
}

/// Opens without waiting for data, so that a change of port is noticed at once.
fn open_port(path: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}

/// Reads until the synth stops, another port is chosen or this one fails.
fn listen(
    mut file: std::fs::File,
    generation: u32,
    reader: &mut Reader,
    tx: &mpsc::SyncSender<AudioCommand>,
    mut remote: Option<&mut RemoteLink>,
    programs: &Programs,
) -> io::Result<()> {
    let mut buf = [0u8; 128];
    let mut pending = Vec::with_capacity(64);

    while RUNNING.load(Ordering::Relaxed) && midi::generation() == generation {
        let reading = midi::remote_enabled() && midi::remote_with_synth();
        let n = read_some(&mut file, &mut buf)?;
        if n > 0 {
            UI.midi_activity();
            pending.extend_from_slice(&buf[..n]);
            // Takes all there is, to see which program changes are the last.
            // A failure shows at the next read.
            while pending.len() < READ_AHEAD {
                match file.read(&mut buf) {
                    Ok(n) if n > 0 => pending.extend_from_slice(&buf[..n]),
                    _ => break,
                }
            }
            let link = remote.as_deref_mut().filter(|_| reading);
            drain_midi(&mut pending, reader, tx, link, programs);
        }
        tell_changes(reader);
        show_screen(reader);
        if let Some(link) = remote.as_deref_mut() {
            if reading {
                link.tick();
            } else {
                link.release_all();
            }
        }
    }
    Ok(())
}

fn drain_midi(
    pending: &mut Vec<u8>,
    reader: &mut Reader,
    tx: &mpsc::SyncSender<AudioCommand>,
    mut remote: Option<&mut RemoteLink>,
    programs: &Programs,
) {
    loop {
        if pending.is_empty() {
            break;
        }
        let selected = instrument::selected();
        if pending[0] == 0xf0 {
            // A SysEx frame may span many raw MIDI reads.
            let end = pending[1..]
                .iter()
                .position(|byte| (0x80..0xf8).contains(byte));
            let Some(end) = end.map(|i| i + 1) else {
                let longest = rev2::program::PROGRAM_EDIT_BUFFER_SYSEX_LEN
                    .max(rev2::program::PROGRAM_DATA_SYSEX_LEN);
                if pending.len() > longest {
                    pending.clear();
                }
                break;
            };
            if pending[end] == 0xf7 && link_message(&pending[..=end], reader, tx, programs) {
                pending.drain(..=end);
                continue;
            }
            // The dumps are the Rev2's.
            if pending[end] == 0xf7 && selected == InstrumentKind::Hesper {
                let frame: Vec<u8> = pending[..=end]
                    .iter()
                    .copied()
                    .filter(|byte| *byte < 0xf8)
                    .collect();
                if let Ok(stored) = rev2::decode::program_edit_buffer(&frame) {
                    if let Err(error) = tx.send(AudioCommand::Patch(stored.into_program().into())) {
                        eprintln!("noctum: could not queue MIDI edit buffer: {}", error);
                    } else {
                        eprintln!("noctum: received Rev2 edit buffer");
                    }
                } else if let Ok(program) = rev2::decode::program_data(&frame) {
                    // A dump of a stored program goes to the store, not to the
                    // sound that plays.
                    let (bank, number) = (program.bank, program.program);
                    if programs.save(bank, number, program.stored.into_program(), false) {
                        eprintln!(
                            "noctum: received Rev2 program bank {} program {}",
                            u16::from(bank) + 1,
                            u16::from(number) + 1
                        );
                    }
                }
                pending.drain(..=end);
            } else if pending[end] == 0xf7 {
                pending.drain(..=end);
            } else {
                pending.drain(..end);
            }
            continue;
        }
        match MidiMessage::try_from(pending.as_slice()) {
            Ok(msg) => {
                let used = msg.bytes_size();
                if let Some(link) = remote.as_deref_mut()
                    && link.take(&msg)
                {
                    pending.drain(..used);
                    continue;
                }
                if selected == InstrumentKind::Selkie {
                    if heard(&msg, midi::selected_channel()) {
                        let now = reader.started.elapsed().as_micros() as u64;
                        // What a NRPN half received meant is gone.
                        reader.decoder = rev2::ControllerDecoder::default();
                        reader.selkie.read(&pending[..used], now, |command| {
                            let _ = tx.send(AudioCommand::Selkie(command));
                        });
                    }
                    pending.drain(..used);
                    continue;
                }
                let channel = msg
                    .channel()
                    .map(|channel| MidiChannel::from_index(channel.index()));
                // Multi Mode says itself which channels play.
                let multi_mode = midi::multi_mode();
                let layer = multi_mode
                    .zip(channel)
                    .and_then(|(multi_mode, channel)| multi_mode.layer(channel));
                let heard = if multi_mode.is_some() {
                    channel.is_none() || layer.is_some()
                } else {
                    heard(&msg, midi::selected_channel())
                };
                match (&msg, channel) {
                    (MidiMessage::ControlChange(_, controller, value), Some(channel))
                        if matches!(u8::from(*controller), 0 | 32) =>
                    {
                        if heard {
                            reader.changes.bank_select(
                                multi_mode,
                                channel,
                                u8::from(*controller),
                                u8::from(*value),
                            );
                        }
                    }
                    (MidiMessage::ProgramChange(_, program), Some(channel)) => {
                        let change = heard
                            .then(|| {
                                reader.changes.program_change(
                                    multi_mode,
                                    channel,
                                    u8::from(*program),
                                )
                            })
                            .flatten();
                        if let Some(change) = change
                            && !superseded(&pending[used..], multi_mode, change.target)
                        {
                            load_program(change, tx, programs);
                        }
                    }
                    _ if heard => message_to_controls(msg, &mut reader.decoder, layer, |control| {
                        // Waits for room: what was read ahead must not be dropped.
                        let _ = tx.send(match channel {
                            Some(channel) => AudioCommand::OnChannel(channel, control),
                            None => AudioCommand::Control(control),
                        });
                    }),
                    _ => {}
                }
                pending.drain(..used);
            }
            Err(wmidi::FromBytesError::NotEnoughBytes) | Err(wmidi::FromBytesError::NoBytes) => {
                break;
            }
            Err(_) => {
                pending.remove(0);
            }
        }
    }
}

/// Answers a message of the link, whichever instrument plays. Whether it was
/// one.
fn link_message(
    message: &[u8],
    reader: &mut Reader,
    tx: &mpsc::SyncSender<AudioCommand>,
    programs: &Programs,
) -> bool {
    let message: Vec<u8> = message.iter().copied().filter(|b| *b < 0xf8).collect();
    let now = reader.started.elapsed().as_millis() as u64;
    let mut device = MiniDevice {
        tx,
        programs,
        selkie: &reader.selkie_programs,
        panel: reader.panel.as_ref(),
    };
    let output = &mut reader.output;
    reader
        .link
        .handle(&message, now, &mut device, &mut |frame| {
            answer(output, frame)
        })
}

/// Sends a subscriber what the panel changed, a turned knob's last value only,
/// at most every [`TELL_EVERY`].
fn tell_changes(reader: &mut Reader) {
    let Some(changes) = &reader.panel_changes else {
        return;
    };
    let now = reader.started.elapsed().as_millis() as u64;
    let watched = reader.link.is_watched(now);
    let send = midi::param_send();
    for (instrument, change) in changes.try_iter() {
        // Selkie's also go out as controllers and NRPN.
        let sent = send != ParamSend::Off && instrument == ids::SELKIE as u8;
        if watched || sent {
            coalesce(&mut reader.told, (instrument, change));
        }
    }
    if reader.told.is_empty() || reader.told_at.elapsed() < TELL_EVERY {
        return;
    }
    reader.told_at = Instant::now();
    let output = &mut reader.output;
    let channel = midi::selected_channel().unwrap_or(0);
    for (instrument, change) in reader.told.drain(..) {
        if instrument == ids::SELKIE as u8
            && let Change::Param(param) = change
            && let Some(&id) = ParamId::ALL.get(param.position as usize)
        {
            param_messages(send, channel, param.layer, id, param.value, |message| {
                answer(output, &message);
            });
        }
        if !watched {
            continue;
        }
        reader.link.report(instrument, change, now, &mut |frame| {
            answer(output, frame);
        });
    }
}

/// Sends a host that watches the next piece of the screen, one a turn of the
/// loop, so that nothing else waits behind a picture.
fn show_screen(reader: &mut Reader) {
    reader.link.set_device(host::device());
    let now = reader.started.elapsed().as_millis() as u64;
    let mirrored = reader.link.is_mirrored(now);
    // A host that went away may have left the shift key down.
    if reader.mirrored
        && !mirrored
        && let Some(panel) = &reader.panel
    {
        let _ = panel.send(Input::Shift(false));
    }
    reader.mirrored = mirrored;
    if !mirrored || reader.link.is_busy() {
        return;
    }
    if let Some(chunk) = reader.screen.next(&PICTURE) {
        let message = reader.link.screen_message(&chunk);
        answer(&mut reader.output, &message);
    }
}

fn coalesce(told: &mut Vec<link::Told>, new: link::Told) {
    let same = |old: &link::Told| match (old.1, new.1) {
        (Change::Param(a), Change::Param(b)) => {
            (old.0, a.layer, a.position) == (new.0, b.layer, b.position)
        }
        (a, b) => (old.0, a) == (new.0, b),
    };
    match told.iter_mut().find(|old| same(old)) {
        Some(old) => *old = new,
        None => told.push(new),
    }
}

/// Sends one message of the link, if the port can be written.
fn answer(output: &mut Option<std::fs::File>, message: &[u8]) {
    let Some(port) = output else {
        return;
    };
    if let Err(error) = send(port, message) {
        eprintln!("noctum: could not answer over MIDI: {error}");
    }
    // Messages that follow each other closely lose bytes on the way.
    thread::sleep(ANSWER_GAP);
}

/// Writes all of `bytes` to a port that does not block.
fn send(port: &mut std::fs::File, mut bytes: &[u8]) -> io::Result<()> {
    let started = Instant::now();
    while !bytes.is_empty() {
        match port.write(bytes) {
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                // A host that no longer reads must not stop the MIDI input.
                if started.elapsed() > RETRY {
                    return Err(error);
                }
                thread::sleep(Duration::from_millis(1));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Whether `rest` has a later Program Change for the same target, which makes
/// loading this one a waste.
fn superseded(rest: &[u8], multi_mode: Option<MultiMode>, target: rev2::ProgramTarget) -> bool {
    rest.windows(2).any(|pair| {
        let [status, program] = [pair[0], pair[1]];
        if status & 0xf0 != 0xc0 || program >= 0x80 {
            return false;
        }
        let channel = status & 0x0f;
        match multi_mode {
            Some(multi_mode) => multi_mode
                .layer(MidiChannel::from_index(channel))
                .is_some_and(|layer| target == rev2::ProgramTarget::Layer(layer)),
            None => {
                target == rev2::ProgramTarget::Whole
                    && midi::selected_channel().is_none_or(|wanted| wanted == channel)
            }
        }
    })
}

/// Reads a stored program and sends it on its way. One that cannot be read
/// changes nothing.
fn load_program(
    change: rev2::ProgramChange,
    tx: &mpsc::SyncSender<AudioCommand>,
    programs: &Programs,
) {
    let rev2::ProgramChange {
        bank,
        program,
        target,
    } = change;
    let number = (u16::from(bank) + 1, u16::from(program) + 1);
    let contents = match programs.load(bank, program) {
        Ok(contents) => contents,
        Err(error) => {
            eprintln!(
                "noctum: cannot load bank {} program {}: {error}",
                number.0, number.1
            );
            return;
        }
    };
    let (command, whose) = match target {
        rev2::ProgramTarget::Whole => (
            AudioCommand::Program {
                bank,
                program,
                contents: contents.into(),
            },
            "",
        ),
        rev2::ProgramTarget::Layer(layer) => (
            AudioCommand::LayerProgram {
                layer,
                contents: Loaded::for_layer(contents),
            },
            match layer {
                LayerId::A => " into layer A",
                LayerId::B => " into layer B",
            },
        ),
    };
    if tx.send(command).is_ok() {
        eprintln!(
            "noctum: Program Change: bank {} program {}{whose}",
            number.0, number.1
        );
    }
}

/// Whether a message is for the channel listened to. Messages that belong to no
/// channel, such as the clock, are for everyone.
fn heard(message: &MidiMessage<'_>, listening: Option<u8>) -> bool {
    match (listening, message.channel()) {
        (Some(wanted), Some(channel)) => channel.index() == wanted,
        _ => true,
    }
}

/// `layer` is the one that the message's channel plays, if it plays only one.
fn message_to_controls(
    message: MidiMessage<'_>,
    decoder: &mut rev2::ControllerDecoder,
    layer: Option<LayerId>,
    mut emit: impl FnMut(ControlMessage),
) {
    if let MidiMessage::ControlChange(channel, controller, value) = message {
        let controller = u8::from(controller);
        let value = u8::from(value);
        if !matches!(controller, 1 | 64 | 120 | 123) {
            if decoder.control_change(channel.index(), controller, value, |update| {
                match layer.map_or(update, |layer| update.for_layer(layer)) {
                    rev2::MidiUpdate::Param {
                        target,
                        param,
                        value,
                    } => emit(ControlMessage::SetParam {
                        target,
                        param: param.into(),
                        value,
                    }),
                    rev2::MidiUpdate::MidiClockMode(mode) => {
                        emit(GlobalParam::MidiClockMode(mode).into());
                    }
                    rev2::MidiUpdate::MasterVolume(volume) => {
                        emit(GlobalParam::MasterVolume(volume).into());
                    }
                    rev2::MidiUpdate::LayerMode(mode) => emit(GlobalParam::LayerMode(mode).into()),
                    rev2::MidiUpdate::SplitPoint(split_point) => {
                        emit(GlobalParam::SplitPoint(split_point).into())
                    }
                    rev2::MidiUpdate::Modulation {
                        target,
                        route,
                        parameter,
                    } => emit(parameter.message(target, route)),
                    rev2::MidiUpdate::EditLayer(layer) => {
                        emit(ControlMessage::SetEditLayer(layer.into()))
                    }
                    rev2::MidiUpdate::SequencerRunning { target, running } => {
                        emit(ControlMessage::RunSequencer {
                            target,
                            command: if running {
                                TransportCommand::Start
                            } else {
                                TransportCommand::Stop
                            },
                        });
                    }
                    // A program's sequences arrive whole, with the program.
                    rev2::MidiUpdate::Sequence { .. }
                    | rev2::MidiUpdate::SequencerRecording { .. } => {}
                }
            }) {
                return;
            }
        }
    }
    if let Some(command) = message_to_control(message) {
        emit(command);
    }
}

fn message_to_control(message: MidiMessage<'_>) -> Option<ControlMessage> {
    match message {
        MidiMessage::NoteOn(_, note, velocity) => Some(ControlMessage::NoteOn {
            note: u8::from(note),
            velocity: u8::from(velocity) as f32 / 127.0,
        }),
        MidiMessage::NoteOff(_, note, _) => Some(ControlMessage::NoteOff {
            note: u8::from(note),
        }),
        MidiMessage::PitchBendChange(_, bend) => Some(ControlMessage::PitchBend {
            value: u16::from(bend) as f32 / 16_383.0 * 2.0 - 1.0,
        }),
        MidiMessage::PolyphonicKeyPressure(_, _, pressure)
        | MidiMessage::ChannelPressure(_, pressure) => Some(ControlMessage::Pressure {
            value: u8::from(pressure) as f32 / 127.0,
        }),
        MidiMessage::ControlChange(_, controller, value) => {
            let controller = u8::from(controller);
            let value = u8::from(value);
            Some(match controller {
                1 => ControlMessage::ModWheel {
                    value: value as f32 / 127.0,
                },
                64 => ControlMessage::SustainPedal {
                    pressed: value >= 64,
                },
                120 | 123 => ControlMessage::AllNotesOff,
                _ => ControlMessage::ControlChange {
                    controller,
                    value: value as f32 / 127.0,
                },
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use wmidi::{Channel, ControlFunction, MidiMessage, Note, U7, Velocity};

    use std::sync::mpsc;

    use noctum::settings::midi;
    use noctum_hesper_panel::ui::nav::Input;

    use noctum::{
        instrument::{self, InstrumentKind},
        programs::Programs,
        selkie,
    };
    use noctum_hesper::instrument::{StoredProgram, midi::encode};

    use super::{AudioCommand, Reader, RemoteLink, drain_midi, heard};
    use noctum_hesper::instrument::{ControlMessage, LayerId, Patch, Program};
    use std::{fs, path::PathBuf, sync::Mutex, time::Duration};

    fn note_on(channel: Channel) -> MidiMessage<'static> {
        MidiMessage::NoteOn(channel, Note::C3, Velocity::MAX)
    }

    #[test]
    fn every_channel_is_heard_when_listening_to_all() {
        assert!(heard(&note_on(Channel::Ch1), None));
        assert!(heard(&note_on(Channel::Ch16), None));
    }

    #[test]
    fn only_the_chosen_channel_is_heard() {
        assert!(heard(&note_on(Channel::Ch3), Some(2)));
        assert!(!heard(&note_on(Channel::Ch4), Some(2)));
        let control = MidiMessage::ControlChange(Channel::Ch1, ControlFunction(U7::MIN), U7::MIN);
        assert!(!heard(&control, Some(2)));
    }

    #[test]
    fn messages_with_no_channel_are_always_heard() {
        assert!(heard(&MidiMessage::TimingClock, Some(2)));
        assert!(heard(&MidiMessage::Start, Some(15)));
    }

    fn cc(channel: Channel, controller: u8, value: u8) -> MidiMessage<'static> {
        MidiMessage::ControlChange(
            channel,
            ControlFunction(U7::new(controller).unwrap()),
            U7::new(value).unwrap(),
        )
    }

    #[test]
    fn the_remote_takes_its_controls_on_every_channel_or_on_the_one_chosen() {
        let (sender, inputs) = mpsc::channel();
        let mut link = RemoteLink::new(sender);

        midi::select_remote_channel(None);
        for channel in [Channel::Ch1, Channel::Ch9, Channel::Ch16] {
            assert!(link.take(&cc(channel, 40, 1)));
            assert_eq!(inputs.try_recv(), Ok(Input::Turn(1)));
        }

        midi::select_remote_channel(Some(15));
        assert!(link.take(&cc(Channel::Ch16, 40, 1)));
        assert_eq!(inputs.try_recv(), Ok(Input::Turn(1)));
        // Another channel's, and the synth's own controls, are the synth's.
        assert!(!link.take(&cc(Channel::Ch1, 40, 1)));
        assert!(!link.take(&cc(Channel::Ch16, 74, 1)));
        assert!(!link.take(&MidiMessage::NoteOn(Channel::Ch16, Note::C3, Velocity::MAX)));
        assert!(inputs.try_recv().is_err());

        midi::select_remote_channel(None);
        assert!(
            !link.take(&cc(Channel::Ch1, 74, 1)),
            "the synth's own control"
        );
    }

    /// Plays `bytes` through the MIDI decoder, as read in the given pieces.
    fn feed(bytes: &[u8], piece: usize) -> (Programs, mpsc::Receiver<AudioCommand>) {
        let dir = std::env::temp_dir().join(format!("noctum-midi-programs-{}", std::process::id()));
        let programs = Programs::open(dir.clone());
        let (tx, rx) = mpsc::sync_channel(16);
        let mut reader = Reader::new(0, selkie::Programs::open(dir.join("selkie")));
        let mut pending = Vec::new();
        for chunk in bytes.chunks(piece) {
            pending.extend_from_slice(chunk);
            drain_midi(&mut pending, &mut reader, &tx, None, &programs);
        }
        (programs, rx)
    }

    #[test]
    fn a_program_dump_is_stored_and_does_not_play_while_an_edit_buffer_plays() {
        let mut patch = StoredProgram::default();
        patch.layer_a.name.push_str("Dumped").unwrap();
        let mut dump = vec![0u8; noctum_hesper::instrument::midi::program::PROGRAM_DATA_SYSEX_LEN];
        let size = encode::program_data(2, 9, &patch, &mut dump).unwrap();
        dump.truncate(size);
        let mut buffer =
            vec![0u8; noctum_hesper::instrument::midi::program::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        let size = encode::program_edit_buffer(&patch, &mut buffer).unwrap();
        buffer.truncate(size);

        // Both in one go and in small pieces, as a port delivers them.
        for piece in [4096, 7] {
            let mut bytes = dump.clone();
            bytes.extend_from_slice(&buffer);
            let (programs, commands) = feed(&bytes, piece);

            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let change = loop {
                if let Some(change) = programs.next_change() {
                    break change;
                }
                assert!(std::time::Instant::now() < until, "the dump was not stored");
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            assert_eq!(
                (change.bank, change.program, change.from_panel),
                (2, 9, false)
            );
            assert_eq!(programs.name(2, 9).as_str(), "Dumped");
            // Only the edit buffer reached the sound.
            assert!(matches!(commands.try_recv(), Ok(AudioCommand::Patch(_))));
            assert!(commands.try_recv().is_err());
        }
    }

    /// The channel and Multi Mode are shared by the tests that set them.
    static SETTINGS: Mutex<()> = Mutex::new(());

    /// Stored programs, named after their slot, and a reader that has them.
    struct Rig {
        dir: PathBuf,
        programs: Programs,
        reader: Reader,
        tx: mpsc::SyncSender<AudioCommand>,
        rx: mpsc::Receiver<AudioCommand>,
    }

    fn rig(name: &str, slots: &[(u8, u8)]) -> Rig {
        let dir = std::env::temp_dir().join(format!("noctum-pc-{name}-{}", std::process::id()));
        let programs = Programs::open(dir.clone());
        for &(bank, program) in slots {
            let mut patch = Patch::default();
            patch.layer_a.name.clear();
            patch
                .layer_a
                .name
                .push_str(&format!("{bank}-{program}"))
                .unwrap();
            assert!(programs.save(bank, program, Program::from(patch), false));
            while programs.next_change().is_none() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let (tx, rx) = mpsc::sync_channel(64);
        Rig {
            programs,
            reader: Reader::new(0, selkie::Programs::open(dir.join("selkie"))),
            dir,
            tx,
            rx,
        }
    }

    /// What the audio thread would get, in short.
    #[derive(Debug, PartialEq)]
    enum Got {
        Whole(u8, u8, String),
        Layer(LayerId, String),
        Note(u8),
        Other,
    }

    impl Rig {
        fn send(&mut self, bytes: &[u8]) -> Vec<Got> {
            let mut pending = bytes.to_vec();
            drain_midi(
                &mut pending,
                &mut self.reader,
                &self.tx,
                None,
                &self.programs,
            );
            self.rx
                .try_iter()
                .map(|command| match command {
                    AudioCommand::Program {
                        bank,
                        program,
                        contents,
                    } => Got::Whole(bank, program, contents.patch.layer_a.name.to_string()),
                    AudioCommand::LayerProgram { layer, contents } => {
                        Got::Layer(layer, contents.patch.layer_a.name.to_string())
                    }
                    AudioCommand::OnChannel(_, ControlMessage::NoteOn { note, .. }) => {
                        Got::Note(note)
                    }
                    _ => Got::Other,
                })
                .collect()
        }
    }

    fn whole(bank: u8, program: u8) -> Got {
        Got::Whole(bank, program, format!("{bank}-{program}"))
    }

    fn layer(layer: LayerId, bank: u8, program: u8) -> Got {
        Got::Layer(layer, format!("{bank}-{program}"))
    }

    #[test]
    fn a_program_change_loads_the_whole_program_on_the_channel_listened_to() {
        let _turn = SETTINGS.lock().unwrap_or_else(|p| p.into_inner());
        midi::select_multi_mode(false);
        midi::select_channel(Some(2));
        let mut rig = rig("whole", &[(0, 5), (3, 5)]);
        assert_eq!(rig.send(&[0xc2, 5]), [whole(0, 5)]);
        // Another channel's Bank Select and Program Change change nothing.
        assert_eq!(rig.send(&[0xb3, 0, 7, 0xc3, 9]), []);
        assert_eq!(rig.send(&[0xc2, 5]), [whole(0, 5)]);
        // CC 0 and CC 32 reach no parameter.
        assert_eq!(rig.send(&[0xb2, 0, 0, 0xb2, 32, 3, 0xc2, 5]), [whole(3, 5)]);
        // An empty slot is the init patch.
        assert_eq!(
            rig.send(&[0xc2, 99]),
            [Got::Whole(3, 99, Patch::default().layer_a.name.to_string())]
        );
        midi::select_channel(None);
        fs::remove_dir_all(rig.dir).unwrap();
    }

    #[test]
    fn in_multi_mode_each_channel_loads_its_layer_from_its_own_bank() {
        let _turn = SETTINGS.lock().unwrap_or_else(|p| p.into_inner());
        midi::select_channel(Some(4));
        midi::select_multi_mode(true);
        let mut rig = rig("multi", &[(1, 8), (2, 8)]);
        let banks = [0xb4, 32, 1, 0xb5, 0, 2, 0xb6, 0, 7];
        assert_eq!(rig.send(&banks), []);
        assert_eq!(rig.send(&[0xc4, 8]), [layer(LayerId::A, 1, 8)]);
        assert_eq!(rig.send(&[0xc5, 8]), [layer(LayerId::B, 2, 8)]);
        assert_eq!(rig.send(&[0xc6, 8]), [], "it plays no layer");
        midi::select_multi_mode(false);
        midi::select_channel(None);
        fs::remove_dir_all(rig.dir).unwrap();
    }

    #[test]
    fn the_last_of_a_burst_of_program_changes_wins_and_no_note_is_lost() {
        let _turn = SETTINGS.lock().unwrap_or_else(|p| p.into_inner());
        midi::select_multi_mode(false);
        midi::select_channel(None);
        let mut rig = rig("burst", &[(0, 3)]);
        let mut bytes = Vec::new();
        for program in [1, 2] {
            bytes.extend_from_slice(&[0xc0, program, 0x90, 60 + program, 100]);
        }
        bytes.extend_from_slice(&[0xc7, 3, 0x90, 70, 100]);
        assert_eq!(
            rig.send(&bytes),
            [Got::Note(61), Got::Note(62), whole(0, 3), Got::Note(70)]
        );

        // In Multi Mode the last one of each layer wins.
        midi::select_multi_mode(true);
        assert_eq!(
            rig.send(&[0xc0, 1, 0xc1, 2, 0xc0, 3, 0xc1, 3]),
            [layer(LayerId::A, 0, 3), layer(LayerId::B, 0, 3)]
        );
        midi::select_multi_mode(false);
        fs::remove_dir_all(rig.dir).unwrap();
    }

    #[test]
    fn only_the_instrument_chosen_is_sent_anything() {
        let _turn = SETTINGS.lock().unwrap_or_else(|p| p.into_inner());
        midi::select_multi_mode(true);
        midi::select_channel(Some(2));
        instrument::select(InstrumentKind::Selkie);
        let mut rig = rig("selkie", &[(0, 5)]);
        let mut send = |bytes: &[u8]| {
            let mut pending = bytes.to_vec();
            drain_midi(&mut pending, &mut rig.reader, &rig.tx, None, &rig.programs);
            assert!(pending.is_empty());
            rig.rx.try_iter().collect::<Vec<_>>()
        };
        // Multi Mode is Hesper's: the channel chosen counts.
        let got = send(&[0x92, 48, 100, 0x90, 48, 100, 0xc2, 5, 0xf8]);
        assert!(matches!(
            got[..],
            [
                AudioCommand::Selkie(selkie::Command::Control(ControlMessage::NoteOn {
                    note: 48,
                    ..
                })),
                AudioCommand::Selkie(selkie::Command::Program {
                    bank: 0,
                    program: 5,
                    ..
                }),
                AudioCommand::Selkie(selkie::Command::Control(ControlMessage::MidiRealtime(_))),
            ]
        ));
        // The Rev2's dumps are not stored.
        let mut dump = vec![0u8; noctum_hesper::instrument::midi::program::PROGRAM_DATA_SYSEX_LEN];
        let size = encode::program_data(2, 9, &StoredProgram::default(), &mut dump).unwrap();
        assert!(send(&dump[..size]).is_empty());
        std::thread::sleep(Duration::from_millis(20));
        assert!(rig.programs.next_change().is_none());

        instrument::select(InstrumentKind::Hesper);
        midi::select_multi_mode(false);
        let mut pending = vec![0x92, 48, 100];
        drain_midi(&mut pending, &mut rig.reader, &rig.tx, None, &rig.programs);
        assert!(matches!(rig.rx.try_recv(), Ok(AudioCommand::OnChannel(..))));
        midi::select_channel(None);
        fs::remove_dir_all(rig.dir).unwrap();
    }

    #[test]
    fn a_program_that_cannot_be_read_changes_nothing() {
        let _turn = SETTINGS.lock().unwrap_or_else(|p| p.into_inner());
        midi::select_multi_mode(false);
        midi::select_channel(None);
        let mut rig = rig("unreadable", &[(0, 1)]);
        fs::write(rig.dir.join("0-002.json"), b"{").unwrap();
        assert_eq!(rig.send(&[0xc0, 2]), []);
        midi::select_multi_mode(true);
        assert_eq!(rig.send(&[0xc0, 2]), []);
        midi::select_multi_mode(false);
        fs::remove_dir_all(rig.dir).unwrap();
    }
}
