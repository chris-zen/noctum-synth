use std::env;
use std::io::{self, Write};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use alsa::pcm::{Access, Format, HwParams, State, PCM};
use alsa::{Direction, ValueOr};
use noctum::output::{AudioOutput, audio_output, set_audio_output};
use synth_core::{ControlMessage, Patch, SynthEngineWithMemory, VOICE_PACKS};

mod midi;

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u32 = 2;
const DEFAULT_PERIOD_FRAMES: u32 = 512;
const DEFAULT_BUFFER_PERIODS: u32 = 3;
const GADGET_DEVICES: [&str; 2] = ["hw:UAC2Gadget,0", "plughw:UAC2Gadget,0"];
const OUTPUT_RETRY: Duration = Duration::from_secs(1);
const ENGINE_STACK_BYTES: usize = 16 * 1024 * 1024;

#[cfg(feature = "perf-zero")]
const RPI_VOICE_PACKS: usize = 1;
#[cfg(feature = "perf-zero")]
const RPI_LAYERS: usize = 1;

#[cfg(not(feature = "perf-zero"))]
const RPI_VOICE_PACKS: usize = VOICE_PACKS;
#[cfg(not(feature = "perf-zero"))]
const RPI_LAYERS: usize = 2;

pub(crate) enum AudioCommand {
	Control(ControlMessage),
	Patch(Box<Patch>),
}

pub(crate) static RUNNING: AtomicBool = AtomicBool::new(true);

fn main() {
	// The images with one physical output keep that route even if toggled.
	let platform = env::var("NOCTUM_PLATFORM").ok();
	let only_output = match platform.as_deref() {
		Some("zero" | "zero2") => Some(AudioOutput::Usb),
		Some("rpi3") => Some(AudioOutput::Onboard),
		_ => None,
	};
	let requested_output = env::var("NOCTUM_AUDIO_OUTPUT").ok();
	set_audio_output(
		only_output
			.or_else(|| requested_output.as_deref().and_then(AudioOutput::parse))
			.unwrap_or(AudioOutput::Onboard),
	);
	install_signal_handlers(only_output.is_none());

	let audio_device = env::var("NOCTUM_AUDIO_DEVICE").ok().filter(|d| !d.is_empty());
	let midi_device = env::var("NOCTUM_MIDI_DEVICE").ok();
	let period_frames = env::var("NOCTUM_PERIOD_FRAMES")
		.ok()
		.and_then(|v| v.parse().ok())
		.unwrap_or(DEFAULT_PERIOD_FRAMES);
	let buffer_periods = env::var("NOCTUM_BUFFER_PERIODS")
		.ok()
		.and_then(|v| v.parse().ok())
		.unwrap_or(DEFAULT_BUFFER_PERIODS);

	eprintln!(
		"noctum: audio={}/{:?} midi={} period={period_frames} rate={SAMPLE_RATE}",
		audio_device.as_deref().unwrap_or("auto"),
		audio_output(),
		midi_device.as_deref().unwrap_or("auto")
	);
	let _ = io::stderr().flush();

	let (control_tx, control_rx) = mpsc::sync_channel::<AudioCommand>(256);

	let midi_tx = control_tx;
	thread::Builder::new()
		.name("noctum-midi".into())
		.spawn(move || {
			if let Err(err) = midi::run_midi_loop(midi_device.as_deref(), midi_tx) {
				eprintln!("noctum: midi thread exited: {err}");
				let _ = io::stderr().flush();
			}
		})
		.expect("spawn midi thread");

	let audio_result = thread::Builder::new()
		.name("noctum-audio".into())
		.stack_size(ENGINE_STACK_BYTES)
		.spawn(move || run_audio_loop(audio_device.as_deref(), period_frames, buffer_periods, control_rx))
		.expect("spawn audio thread")
		.join();

	match audio_result {
		Ok(Ok(())) => {}
		Ok(Err(err)) => {
			eprintln!("noctum: audio error: {err}");
			let _ = io::stderr().flush();
			process::exit(1);
		}
		Err(_) => {
			eprintln!("noctum: audio thread panicked");
			let _ = io::stderr().flush();
			process::exit(1);
		}
	}
}

/// Converts engine output to the PCM's sample format and writes one period.
struct PeriodWriter {
	i16_buf: Vec<i16>,
	i32_buf: Vec<i32>,
	bytes: Vec<u8>,
}

impl PeriodWriter {
	fn new(samples: usize) -> Self {
		Self {
			i16_buf: vec![0; samples],
			i32_buf: vec![0; samples],
			bytes: vec![0; samples * 3],
		}
	}

	fn write(&mut self, pcm: &PCM, format: Format, float_buf: &[f32]) -> Result<usize, String> {
		let result = match format {
			Format::S16LE => {
				for (dst, sample) in self.i16_buf.iter_mut().zip(float_buf) {
					*dst = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
				}
				pcm.io_i16()
					.map_err(|err| format!("pcm io i16: {err}"))?
					.writei(&self.i16_buf)
			}
			Format::S243LE => {
				for (i, sample) in float_buf.iter().enumerate() {
					let v = (sample.clamp(-1.0, 1.0) * 8_388_607.0) as i32;
					let o = i * 3;
					self.bytes[o] = (v & 0xff) as u8;
					self.bytes[o + 1] = ((v >> 8) & 0xff) as u8;
					self.bytes[o + 2] = ((v >> 16) & 0xff) as u8;
				}
				pcm.io_bytes().writei(&self.bytes)
			}
			Format::S32LE => {
				for (dst, sample) in self.i32_buf.iter_mut().zip(float_buf) {
					*dst = (sample.clamp(-1.0, 1.0) * 2_147_483_647.0) as i32;
				}
				pcm.io_i32()
					.map_err(|err| format!("pcm io i32: {err}"))?
					.writei(&self.i32_buf)
			}
			other => return Err(format!("unsupported PCM format {other}")),
		};
		result.map_err(|err| format!("errno={} {err}", err.errno()))
	}
}

fn errno_of(msg: &str) -> Option<i32> {
	msg.strip_prefix("errno=")?.split_whitespace().next()?.parse().ok()
}

/// An open playback PCM and which output it is.
struct Sink {
	pcm: PCM,
	format: Format,
	kind: AudioOutput,
}

/// Fade length when switching outputs, ~21 ms at 48 kHz.
const FADE_FRAMES: f32 = 1024.0;

/// Moves `gain` toward `target` one frame at a time while scaling the buffer.
fn apply_gain(buf: &mut [f32], gain: &mut f32, target: f32) {
	let step = 1.0 / FADE_FRAMES;
	for frame in buf.chunks_exact_mut(CHANNELS as usize) {
		if *gain < target {
			*gain = (*gain + step).min(target);
		} else if *gain > target {
			*gain = (*gain - step).max(target);
		}
		for sample in frame {
			*sample *= *gain;
		}
	}
}

fn run_audio_loop(
	device: Option<&str>,
	period_frames: u32,
	buffer_periods: u32,
	control_rx: mpsc::Receiver<AudioCommand>,
) -> Result<(), String> {
	let rate = SAMPLE_RATE;
	let effects_memory = vec![0.0f32; rate as usize * 4].into_boxed_slice();
	let mut engine = SynthEngineWithMemory::<_, RPI_VOICE_PACKS, RPI_LAYERS>::new_with_effects_memory(
		rate as f32,
		effects_memory,
	)
	.map_err(|err| format!("engine init: {err:?}"))?;

	let samples_per_period = period_frames as usize * CHANNELS as usize;
	let mut float_buf = vec![0.0f32; samples_per_period];
	let mut writer = PeriodWriter::new(samples_per_period);
	let pace = Duration::from_micros(period_frames as u64 * 1_000_000 / rate as u64);

	let mut sink: Option<Sink> = None;
	let mut gain = 0.0f32;
	let mut next_open = Instant::now();
	let mut warned_for: Option<AudioOutput> = None;

	while RUNNING.load(Ordering::Relaxed) {
		while let Ok(msg) = control_rx.try_recv() {
			match msg {
				AudioCommand::Control(control) => engine.handle_control(control),
				AudioCommand::Patch(patch) => engine.apply_patch_owned(*patch),
			}
		}
		engine.process_interleaved(&mut float_buf, CHANNELS as usize);

		let desired = audio_output();
		let switching = sink.as_ref().is_some_and(|s| s.kind != desired);
		// Fade to silence before an output goes away, and in when one opens.
		let target = if sink.is_some() && !switching { 1.0 } else { 0.0 };
		apply_gain(&mut float_buf, &mut gain, target);

		let Some(active) = sink.as_ref() else {
			// No output yet: keep the engine running at real time and retry.
			if Instant::now() >= next_open {
				next_open = Instant::now() + OUTPUT_RETRY;
				match open_sink(desired, device, period_frames, buffer_periods) {
					Ok(opened) => {
						eprintln!("noctum: output {desired:?} opened, format={}", opened.format);
						let _ = io::stderr().flush();
						warned_for = None;
						sink = Some(opened);
						gain = 0.0;
						continue;
					}
					Err(err) => {
						// Log once per output, not on every retry.
						if warned_for != Some(desired) {
							warned_for = Some(desired);
							eprintln!("noctum: output {desired:?} unavailable (retrying): {err}");
							let _ = io::stderr().flush();
						}
					}
				}
			}
			thread::sleep(pace);
			continue;
		};

		let usb = active.kind == AudioOutput::Usb;
		let mut failed = false;
		match writer.write(&active.pcm, active.format, &float_buf) {
			Ok(_) => {}
			Err(msg) => match errno_of(&msg) {
				Some(libc::EPIPE) => {
					eprintln!("noctum: underrun, recovering");
					active.pcm.prepare().map_err(|e| format!("pcm prepare: {e}"))?;
				}
				Some(libc::ESTRPIPE) => {
					while active.pcm.state() == State::Suspended {
						thread::sleep(Duration::from_millis(1));
						let _ = active.pcm.resume();
					}
					active.pcm.prepare().map_err(|e| format!("pcm prepare: {e}"))?;
				}
				Some(libc::EIO) if usb => {
					// ALSA can time out while the USB host isn't reading the input.
					// The PCM is still running and can resume as soon as the host reads.
					thread::sleep(Duration::from_millis(100));
				}
				_ => {
					eprintln!("noctum: pcm write failed, closing output: {msg}");
					failed = true;
				}
			},
		}

		if failed || (switching && gain == 0.0) {
			if let Some(old) = sink.take() {
				let _ = old.pcm.drop();
			}
			gain = 0.0;
			next_open = Instant::now();
		}
	}

	if let Some(active) = sink {
		let _ = active.pcm.drain();
	}
	Ok(())
}

/// Sound cards other than the USB gadget, as `hw` / `plughw` device names.
fn onboard_devices() -> Vec<String> {
	let Ok(cards) = std::fs::read_to_string("/proc/asound/cards") else {
		return Vec::new();
	};
	let mut out = Vec::new();
	for line in cards.lines() {
		// " 0 [audiocodec    ]: sun50iw9-codec - audiocodec"
		let Some((index, rest)) = line.trim_start().split_once(' ') else {
			continue;
		};
		if index.parse::<u32>().is_err() {
			continue;
		}
		let Some(id) = rest.trim_start().strip_prefix('[').and_then(|r| r.split(']').next()) else {
			continue;
		};
		let id = id.trim();
		if id.eq_ignore_ascii_case("UAC2Gadget") || id.eq_ignore_ascii_case("Loopback") {
			continue;
		}
		out.push(format!("hw:{id},0"));
		out.push(format!("plughw:{id},0"));
	}
	out
}

/// Opens an output. `device` (`NOCTUM_AUDIO_DEVICE`) overrides the onboard cards.
fn open_sink(
	kind: AudioOutput,
	device: Option<&str>,
	period_frames: u32,
	buffer_periods: u32,
) -> Result<Sink, String> {
	let mut candidates: Vec<String> = Vec::new();
	match kind {
		AudioOutput::Onboard => {
			if let Some(device) = device {
				candidates.push(device.to_string());
			} else {
				candidates.extend(onboard_devices());
			}
		}
		AudioOutput::Usb => candidates.extend(GADGET_DEVICES.iter().map(|d| d.to_string())),
	}

	let mut last_err = String::from("no PCM candidates");
	let mut tried = std::collections::BTreeSet::new();
	for name in candidates {
		if !tried.insert(name.clone()) {
			continue;
		}
		match try_open_pcm(&name, period_frames, buffer_periods) {
			Ok((pcm, format)) => {
				eprintln!("noctum: opened PCM `{name}`");
				return Ok(Sink { pcm, format, kind });
			}
			Err(err) => last_err = format!("`{name}`: {err}"),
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

fn install_signal_handlers(can_switch_output: bool) {
	unsafe extern "C" fn handler(_: libc::c_int) {
		RUNNING.store(false, Ordering::Relaxed);
	}
	unsafe extern "C" fn toggle_handler(_: libc::c_int) {
		set_audio_output(audio_output().toggled());
	}
	unsafe extern "C" fn usb_handler(_: libc::c_int) {
		set_audio_output(AudioOutput::Usb);
	}
	unsafe extern "C" fn onboard_handler(_: libc::c_int) {
		set_audio_output(AudioOutput::Onboard);
	}
	unsafe {
		libc::signal(libc::SIGINT, handler as *const () as libc::sighandler_t);
		libc::signal(libc::SIGTERM, handler as *const () as libc::sighandler_t);
		for (signal, handler) in [
			(libc::SIGUSR1, toggle_handler as *const ()),
			(libc::SIGUSR2, usb_handler as *const ()),
			(libc::SIGHUP, onboard_handler as *const ()),
		] {
			libc::signal(signal, if can_switch_output { handler as libc::sighandler_t } else { libc::SIG_IGN });
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn fade_out_is_monotonic_and_reaches_silence() {
		let mut buf = vec![1.0f32; FADE_FRAMES as usize * 2 * CHANNELS as usize];
		let mut gain = 1.0;
		apply_gain(&mut buf, &mut gain, 0.0);
		let left: Vec<f32> = buf.iter().step_by(CHANNELS as usize).copied().collect();
		assert!(left.windows(2).all(|w| w[1] <= w[0]));
		assert!(left[0] > 0.99 && gain == 0.0 && *left.last().unwrap() == 0.0);
		// No step bigger than one fade increment: no click.
		assert!(left.windows(2).all(|w| w[0] - w[1] <= 1.0 / FADE_FRAMES + 1e-6));
	}

	#[test]
	fn fade_in_starts_silent() {
		let mut buf = vec![1.0f32; 64 * CHANNELS as usize];
		let mut gain = 0.0;
		apply_gain(&mut buf, &mut gain, 1.0);
		assert!(buf[0] < 0.01 && buf.windows(2).all(|w| w[1] >= w[0]));
	}
}
