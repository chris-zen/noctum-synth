use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use synth_core::prophet_rev2::ControlMessage;
use synth_core::prophet_rev2::midi as rev2;
use wmidi::MidiMessage;

use crate::RUNNING;
use std::sync::atomic::Ordering;

pub fn run_midi_loop(
	device_override: Option<&str>,
	tx: mpsc::SyncSender<ControlMessage>,
) -> io::Result<()> {
	let path = match device_override {
		Some(dev) if !dev.is_empty() => PathBuf::from(dev),
		_ => wait_for_rawmidi()?,
	};
	eprintln!("synth-rpi: opening MIDI {}", path.display());

	let mut file = std::fs::File::open(&path)?;
	let mut decoder = rev2::ControllerDecoder::default();
	let mut buf = [0u8; 128];
	let mut pending = Vec::with_capacity(64);

	while RUNNING.load(Ordering::Relaxed) {
		match file.read(&mut buf) {
			Ok(0) => thread::sleep(Duration::from_millis(5)),
			Ok(n) => {
				pending.extend_from_slice(&buf[..n]);
				drain_midi(&mut pending, &mut decoder, &tx);
			}
			Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
				thread::sleep(Duration::from_millis(1));
			}
			Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
			Err(err) => return Err(err),
		}
	}
	Ok(())
}

fn wait_for_rawmidi() -> io::Result<PathBuf> {
	for _ in 0..100 {
		if let Some(path) = find_rawmidi() {
			return Ok(path);
		}
		thread::sleep(Duration::from_millis(100));
	}
	Err(io::Error::new(
		io::ErrorKind::NotFound,
		"no ALSA rawmidi device under /dev/snd",
	))
}

fn find_rawmidi() -> Option<PathBuf> {
	let dir = Path::new("/dev/snd");
	let entries = std::fs::read_dir(dir).ok()?;
	let mut devices: Vec<PathBuf> = entries
		.filter_map(|e| e.ok())
		.map(|e| e.path())
		.filter(|p| {
			p.file_name()
				.and_then(|n| n.to_str())
				.is_some_and(|n| n.starts_with("midi"))
		})
		.collect();
	devices.sort();
	devices.into_iter().next()
}

fn drain_midi(
	pending: &mut Vec<u8>,
	decoder: &mut rev2::ControllerDecoder,
	tx: &mpsc::SyncSender<ControlMessage>,
) {
	loop {
		if pending.is_empty() {
			break;
		}
		match MidiMessage::try_from(pending.as_slice()) {
			Ok(msg) => {
				let used = msg.bytes_size();
				message_to_controls(msg, decoder, |control| {
					let _ = tx.try_send(control);
				});
				pending.drain(..used);
			}
			Err(wmidi::FromBytesError::NotEnoughBytes)
			| Err(wmidi::FromBytesError::NoBytes) => break,
			Err(_) => {
				pending.remove(0);
			}
		}
	}
}

fn message_to_controls(
	message: MidiMessage<'_>,
	decoder: &mut rev2::ControllerDecoder,
	mut emit: impl FnMut(ControlMessage),
) {
	if let MidiMessage::ControlChange(channel, controller, value) = message {
		let controller = u8::from(controller);
		let value = u8::from(value);
		if !matches!(controller, 1 | 64 | 120 | 123) {
			if decoder.control_change(channel.index(), controller, value, |update| match update {
				rev2::MidiUpdate::Param {
					target,
					param,
					value,
				} => emit(ControlMessage::SetParam {
					target,
					param,
					value,
				}),
				rev2::MidiUpdate::MidiClockMode(mode) => {
					emit(ControlMessage::SetMidiClockMode(mode));
				}
				rev2::MidiUpdate::MasterVolume(volume) => {
					emit(ControlMessage::SetMasterVolume(volume));
				}
				rev2::MidiUpdate::LayerMode(mode) => emit(ControlMessage::SetLayerMode(mode)),
				rev2::MidiUpdate::SplitPoint(split_point) => {
					emit(ControlMessage::SetSplitPoint(split_point))
				}
				rev2::MidiUpdate::Modulation {
					target,
					route,
					parameter,
				} => emit(ControlMessage::SetModulationParam {
					target,
					route,
					parameter,
				}),
				rev2::MidiUpdate::EditLayer(layer) => emit(ControlMessage::SetEditLayer(layer)),
				rev2::MidiUpdate::Sequence { target, update } => {
					emit(ControlMessage::SetSequence { target, update })
				}
				rev2::MidiUpdate::SequencerRunning { target, running } => {
					emit(ControlMessage::SetSequencerRunning { target, running })
				}
				rev2::MidiUpdate::SequencerRecording { target, recording } => {
					emit(ControlMessage::SequencerRecord {
						target,
						command: if recording {
							synth_core::prophet_rev2::SequencerRecordCommand::Start
						} else {
							synth_core::prophet_rev2::SequencerRecordCommand::Stop
						},
					})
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
