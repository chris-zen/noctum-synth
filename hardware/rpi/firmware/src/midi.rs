use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use synth_core::midi::MidiChannel;
use synth_prophet::rev2::{
	ControlMessage, GlobalParam, LayerId, TransportCommand, midi as rev2,
};
use wmidi::MidiMessage;

use noctum::{programs::Programs, remote::Remote, settings::midi};
use synth_prophet_rev2_panel::ui::nav::Input;

use crate::{AudioCommand, RUNNING, UI};
use std::sync::atomic::Ordering;

/// How long to wait before looking for a port again.
const RETRY: Duration = Duration::from_millis(500);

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
/// sent as dumps are stored in `programs`.
pub fn run_midi_loop(
	device_override: Option<&str>,
	tx: mpsc::SyncSender<AudioCommand>,
	mut remote: Option<RemoteLink>,
	programs: &Programs,
) -> io::Result<()> {
	let fixed = device_override
		.filter(|device| !device.is_empty())
		.map(PathBuf::from);
	let mut last_failure = None;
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
		if let Err(error) = listen(file, generation, &tx, remote.as_mut(), programs) {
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
	tx: &mpsc::SyncSender<AudioCommand>,
	mut remote: Option<&mut RemoteLink>,
	programs: &Programs,
) -> io::Result<()> {
	let mut decoder = rev2::ControllerDecoder::default();
	let mut buf = [0u8; 128];
	let mut pending = Vec::with_capacity(64);

	while RUNNING.load(Ordering::Relaxed) && midi::generation() == generation {
		let reading = midi::remote_enabled() && midi::remote_with_synth();
		let n = read_some(&mut file, &mut buf)?;
		if n > 0 {
			UI.midi_activity();
			pending.extend_from_slice(&buf[..n]);
			let link = remote.as_deref_mut().filter(|_| reading);
			drain_midi(&mut pending, &mut decoder, tx, link, programs);
		}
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
	decoder: &mut rev2::ControllerDecoder,
	tx: &mpsc::SyncSender<AudioCommand>,
	mut remote: Option<&mut RemoteLink>,
	programs: &Programs,
) {
	loop {
		if pending.is_empty() {
			break;
		}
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
			if pending[end] == 0xf7 {
				let frame: Vec<u8> = pending[..=end]
					.iter()
					.copied()
					.filter(|byte| *byte < 0xf8)
					.collect();
				if let Ok(stored) = rev2::decode::program_edit_buffer(&frame) {
					if let Err(error) = tx.try_send(AudioCommand::Patch(stored.into_program().into())) {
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
				if heard {
					message_to_controls(msg, decoder, layer, |control| {
						let _ = tx.try_send(match channel {
							Some(channel) => AudioCommand::OnChannel(channel, control),
							None => AudioCommand::Control(control),
						});
					});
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
			if decoder.control_change(channel.index(), controller, value, |update| match layer
				.map_or(update, |layer| update.for_layer(layer))
			{
				rev2::MidiUpdate::Param {
					target,
					param,
					value,
				} => emit(
					ControlMessage::SetParam {
						target,
						param: param.into(),
						value,
					},
				),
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
				rev2::MidiUpdate::Sequence { .. } | rev2::MidiUpdate::SequencerRecording { .. } => {}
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
	use synth_prophet_rev2_panel::ui::nav::Input;

	use noctum::programs::Programs;
	use synth_prophet::rev2::{StoredProgram, midi::encode};

	use super::{AudioCommand, RemoteLink, drain_midi, heard};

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
		let programs = Programs::open(dir);
		let (tx, rx) = mpsc::sync_channel(16);
		let mut decoder = synth_prophet::rev2::midi::ControllerDecoder::default();
		let mut pending = Vec::new();
		for chunk in bytes.chunks(piece) {
			pending.extend_from_slice(chunk);
			drain_midi(&mut pending, &mut decoder, &tx, None, &programs);
		}
		(programs, rx)
	}

	#[test]
	fn a_program_dump_is_stored_and_does_not_play_while_an_edit_buffer_plays() {
		let mut patch = StoredProgram::default();
		patch.layer_a.name.push_str("Dumped").unwrap();
		let mut dump = vec![0u8; synth_prophet::rev2::midi::program::PROGRAM_DATA_SYSEX_LEN];
		let size = encode::program_data(2, 9, &patch, &mut dump).unwrap();
		dump.truncate(size);
		let mut buffer =
			vec![0u8; synth_prophet::rev2::midi::program::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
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
}
