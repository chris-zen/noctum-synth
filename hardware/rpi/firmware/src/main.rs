use std::env;
use std::io::{self, Write};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use alsa::pcm::{Access, Format, HwParams, State, PCM};
use alsa::{Direction, ValueOr};
use synth_core::VOICE_PACKS;
use synth_prophet::rev2::{ControlMessage, SynthEngineWithMemory};

mod midi;

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u32 = 2;
const DEFAULT_PERIOD_FRAMES: u32 = 512;
const DEFAULT_BUFFER_PERIODS: u32 = 3;
const ENGINE_STACK_BYTES: usize = 16 * 1024 * 1024;

#[cfg(feature = "perf-zero")]
const RPI_VOICE_PACKS: usize = 1;
#[cfg(feature = "perf-zero")]
const RPI_LAYERS: usize = 1;

#[cfg(not(feature = "perf-zero"))]
const RPI_VOICE_PACKS: usize = VOICE_PACKS;
#[cfg(not(feature = "perf-zero"))]
const RPI_LAYERS: usize = 2;

pub(crate) static RUNNING: AtomicBool = AtomicBool::new(true);

fn main() {
	install_signal_handlers();
	let _ = io::stderr().flush();

	let audio_device =
		env::var("SYNTH_AUDIO_DEVICE").unwrap_or_else(|_| "hw:UAC2Gadget,0".to_string());
	let midi_device = env::var("SYNTH_MIDI_DEVICE").ok();
	let period_frames = env::var("SYNTH_PERIOD_FRAMES")
		.ok()
		.and_then(|v| v.parse().ok())
		.unwrap_or(DEFAULT_PERIOD_FRAMES);
	let buffer_periods = env::var("SYNTH_BUFFER_PERIODS")
		.ok()
		.and_then(|v| v.parse().ok())
		.unwrap_or(DEFAULT_BUFFER_PERIODS);

	eprintln!(
		"synth-rpi: audio={audio_device} midi={} period={period_frames} rate={SAMPLE_RATE}",
		midi_device.as_deref().unwrap_or("auto")
	);
	let _ = io::stderr().flush();

	let (control_tx, control_rx) = mpsc::sync_channel::<ControlMessage>(256);

	let midi_tx = control_tx;
	thread::Builder::new()
		.name("synth-midi".into())
		.spawn(move || {
			if let Err(err) = midi::run_midi_loop(midi_device.as_deref(), midi_tx) {
				eprintln!("synth-rpi: midi thread exited: {err}");
				let _ = io::stderr().flush();
			}
		})
		.expect("spawn midi thread");

	let audio_result = thread::Builder::new()
		.name("synth-audio".into())
		.stack_size(ENGINE_STACK_BYTES)
		.spawn(move || run_audio_loop(&audio_device, period_frames, buffer_periods, control_rx))
		.expect("spawn audio thread")
		.join();

	match audio_result {
		Ok(Ok(())) => {}
		Ok(Err(err)) => {
			eprintln!("synth-rpi: audio error: {err}");
			let _ = io::stderr().flush();
			process::exit(1);
		}
		Err(_) => {
			eprintln!("synth-rpi: audio thread panicked");
			let _ = io::stderr().flush();
			process::exit(1);
		}
	}
}

fn run_audio_loop(
	device: &str,
	period_frames: u32,
	buffer_periods: u32,
	control_rx: mpsc::Receiver<ControlMessage>,
) -> Result<(), String> {
	let (pcm, format) = open_playback(device, period_frames, buffer_periods)?;

	let (rate, period) = {
		let hwp = pcm
			.hw_params_current()
			.map_err(|err| format!("hw params current: {err}"))?;
		(
			hwp.get_rate().unwrap_or(SAMPLE_RATE),
			hwp.get_period_size().unwrap_or(period_frames as alsa::pcm::Frames) as usize,
		)
	};
	eprintln!("synth-rpi: negotiated rate={rate} period_frames={period} format={format}");
	let _ = io::stderr().flush();

	let effects_memory = vec![0.0f32; rate as usize * 4].into_boxed_slice();
	let mut engine = SynthEngineWithMemory::<_, RPI_VOICE_PACKS, RPI_LAYERS>::new_with_effects_memory(
		rate as f32,
		effects_memory,
	)
	.map_err(|err| format!("engine init: {err:?}"))?;

	let samples_per_period = period * CHANNELS as usize;
	let mut float_buf = vec![0.0f32; samples_per_period];
	let mut pcm_i16 = vec![0i16; samples_per_period];
	let mut pcm_i32 = vec![0i32; samples_per_period];
	let mut pcm_bytes = vec![0u8; samples_per_period * 3];

	while RUNNING.load(Ordering::Relaxed) {
		while let Ok(msg) = control_rx.try_recv() {
			engine.handle_control(msg);
		}

		engine.process_interleaved(&mut float_buf, CHANNELS as usize);

		let write_result = match format {
			Format::S16LE => {
				for (dst, sample) in pcm_i16.iter_mut().zip(float_buf.iter()) {
					let clamped = sample.clamp(-1.0, 1.0);
					*dst = (clamped * 32767.0) as i16;
				}
				pcm.io_i16()
					.map_err(|err| format!("pcm io i16: {err}"))?
					.writei(&pcm_i16)
			}
			Format::S243LE => {
				for (i, sample) in float_buf.iter().enumerate() {
					let v = (sample.clamp(-1.0, 1.0) * 8_388_607.0) as i32;
					let o = i * 3;
					pcm_bytes[o] = (v & 0xff) as u8;
					pcm_bytes[o + 1] = ((v >> 8) & 0xff) as u8;
					pcm_bytes[o + 2] = ((v >> 16) & 0xff) as u8;
				}
				pcm.io_bytes().writei(&pcm_bytes)
			}
			Format::S32LE => {
				for (dst, sample) in pcm_i32.iter_mut().zip(float_buf.iter()) {
					let clamped = sample.clamp(-1.0, 1.0);
					*dst = (clamped * 2_147_483_647.0) as i32;
				}
				pcm.io_i32()
					.map_err(|err| format!("pcm io i32: {err}"))?
					.writei(&pcm_i32)
			}
			other => return Err(format!("unsupported PCM format {other}")),
		};

		match write_result {
			Ok(_) => {}
			Err(err) if err.errno() == libc::EPIPE => {
				eprintln!("synth-rpi: underrun, recovering");
				pcm.prepare().map_err(|e| format!("pcm prepare: {e}"))?;
			}
			Err(err) if err.errno() == libc::ESTRPIPE => {
				while pcm.state() == State::Suspended {
					thread::sleep(Duration::from_millis(1));
					let _ = pcm.resume();
				}
				pcm.prepare().map_err(|e| format!("pcm prepare: {e}"))?;
			}
			Err(err) => return Err(format!("pcm write: {err}")),
		}
	}

	let _ = pcm.drain();
	Ok(())
}

fn open_playback(device: &str, period_frames: u32, buffer_periods: u32) -> Result<(PCM, Format), String> {
	let candidates = [
		device.to_string(),
		"hw:UAC2Gadget,0".to_string(),
		"plughw:UAC2Gadget,0".to_string(),
		"hw:2,0".to_string(),
	];
	let mut last_err = String::from("no PCM candidates");
	let mut tried = std::collections::BTreeSet::new();

	for name in candidates {
		if !tried.insert(name.clone()) {
			continue;
		}
		match try_open_pcm(&name, period_frames, buffer_periods) {
			Ok((pcm, format)) => {
				eprintln!("synth-rpi: opened PCM `{name}` format={format}");
				let _ = io::stderr().flush();
				return Ok((pcm, format));
			}
			Err(err) => {
				eprintln!("synth-rpi: open `{name}` failed: {err}");
				let _ = io::stderr().flush();
				last_err = err;
			}
		}
	}
	Err(last_err)
}

fn try_open_pcm(
	device: &str,
	period_frames: u32,
	buffer_periods: u32,
) -> Result<(PCM, Format), String> {
	// UAC2 gadget is configured with p_ssize=3 (S24_3LE). Prefer that, then
	// fall back for plughw / other cards.
	let formats = [Format::s24_3(), Format::s32(), Format::s16()];
	let mut last_err = String::from("no formats");

	for format in formats {
		match try_open_pcm_format(device, period_frames, buffer_periods, format) {
			Ok(pcm) => return Ok((pcm, format)),
			Err(err) => last_err = err,
		}
	}
	Err(last_err)
}

fn try_open_pcm_format(
	device: &str,
	period_frames: u32,
	buffer_periods: u32,
	format: Format,
) -> Result<PCM, String> {
	let pcm = PCM::new(device, Direction::Playback, false)
		.map_err(|err| format!("open PCM `{device}`: {err}"))?;

	{
		let hwp = HwParams::any(&pcm).map_err(|err| format!("hw params: {err}"))?;
		hwp.set_channels(CHANNELS)
			.map_err(|err| format!("set channels: {err}"))?;
		hwp.set_rate(SAMPLE_RATE, ValueOr::Nearest)
			.map_err(|err| format!("set rate: {err}"))?;
		hwp.set_format(format)
			.map_err(|err| format!("set format {format}: {err}"))?;
		hwp.set_access(Access::RWInterleaved)
			.map_err(|err| format!("set access: {err}"))?;
		hwp.set_period_size_near(period_frames as alsa::pcm::Frames, ValueOr::Nearest)
			.map_err(|err| format!("set period: {err}"))?;
		hwp.set_buffer_size_near((period_frames * buffer_periods) as alsa::pcm::Frames)
			.map_err(|err| format!("set buffer: {err}"))?;
		pcm.hw_params(&hwp)
			.map_err(|err| format!("apply hw params ({format}): {err}"))?;
	}
	Ok(pcm)
}

fn install_signal_handlers() {
	unsafe extern "C" fn handler(_: libc::c_int) {
		RUNNING.store(false, Ordering::Relaxed);
	}
	unsafe {
		libc::signal(libc::SIGINT, handler as *const () as libc::sighandler_t);
		libc::signal(libc::SIGTERM, handler as *const () as libc::sighandler_t);
	}
}
