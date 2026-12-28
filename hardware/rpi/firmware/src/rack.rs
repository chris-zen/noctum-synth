//! The audio thread's instruments: which one plays, and the change from one to
//! the other.
//!
//! The Rev2's engine stays with the audio loop, which drives it in parts
//! ([`Engine`]); Chimera's is here. Both live for the whole run, so that a change
//! allocates and frees nothing. It happens while the output is silent.

use noctum::{chimera, instrument::InstrumentKind};
use synth_core::jobs::{JobRunner, PhasedEngine};
use synth_prophet::rev2::{ControlMessage, GlobalParam, LayerId, LayerTarget, TransportCommand};
use synth_prophet_rev2_panel::{UiStatus, ui::mirror::Feed};

use crate::Engine;

/// The most the Rev2 goes on rendering unheard after it was left, in seconds.
const TAIL_SECONDS: u32 = 20;
/// The silence that says it has died away: longer than the gap between echoes.
const QUIET_SECONDS: f32 = 2.5;
const SILENCE: f32 = 1.0e-4;

/// The program an instrument plays, and whether it was edited since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Playing {
	pub program: Option<(u8, u8)>,
	pub edited: bool,
}

impl Playing {
	/// What the status says of the instrument that plays.
	pub fn of(status: &UiStatus) -> Self {
		let loaded = status.program();
		Self {
			program: loaded.program,
			edited: loaded.edited,
		}
	}

	fn show(self, status: &UiStatus) {
		match self.program {
			Some((bank, program)) => status.set_program(bank, program),
			None => status.clear_program(),
		}
		if self.edited {
			status.mark_edited();
		}
	}
}

/// The Rev2 dying away after it was left. It has no way to cut what sounds, so
/// it goes on unheard: else its releases and echoes would be there, frozen, the
/// next time it plays.
struct Tail {
	/// Frames left until it is stopped all the same.
	left: u32,
	/// Frames of silence in a row.
	quiet: u32,
	quiet_enough: u32,
}

pub struct Rack {
	pub chimera: chimera::Synth,
	active: InstrumentKind,
	/// The program of the instrument that does not play; the one that does is in
	/// the status.
	parked: Playing,
	tail: Option<Tail>,
	sample_rate: u32,
}

impl Rack {
	/// `active` plays, and `status` has its program; `parked` is the other's.
	pub fn new(
		chimera: chimera::Synth,
		active: InstrumentKind,
		parked: Playing,
		sample_rate: u32,
	) -> Self {
		Self {
			chimera,
			active,
			parked,
			tail: None,
			sample_rate,
		}
	}

	pub fn active(&self) -> InstrumentKind {
		self.active
	}

	/// The program of `kind`, playing or not.
	pub fn playing(&self, kind: InstrumentKind, status: &UiStatus) -> Playing {
		if kind == self.active {
			Playing::of(status)
		} else {
			self.parked
		}
	}

	/// Makes `to` the instrument that plays. The one left lets go of every note,
	/// pedal and wheel, and its sequencer stops. Call it with the output silent.
	pub fn switch(
		&mut self,
		to: InstrumentKind,
		engine: &mut Engine,
		feed: &mut Feed,
		status: &UiStatus,
	) {
		if to == self.active {
			return;
		}
		match self.active {
			InstrumentKind::Rev2 => {
				let_go(engine);
				self.tail = Some(Tail {
					left: self.sample_rate * TAIL_SECONDS,
					quiet: 0,
					quiet_enough: (self.sample_rate as f32 * QUIET_SECONDS) as u32,
				});
			}
			InstrumentKind::Chimera => self.chimera.let_go(),
		}
		let left = Playing::of(status);
		self.parked.show(status);
		self.parked = left;
		self.active = to;
		match to {
			InstrumentKind::Rev2 => {
				self.tail = None;
				engine.handle_control(GlobalParam::MasterVolume(status.master_volume()));
				feed.program_changed();
			}
			InstrumentKind::Chimera => self.chimera.take_up(status.master_volume()),
		}
	}

	/// Renders what is left of the Rev2 into `scratch`, which nothing hears.
	pub fn render_tail(
		&mut self,
		engine: &mut Engine,
		scratch: &mut [f32],
		channels: usize,
		runner: &mut impl JobRunner,
	) {
		let Some(tail) = self.tail.as_mut() else {
			return;
		};
		engine.process_interleaved_with_jobs(scratch, channels, runner);
		let frames = (scratch.len() / channels) as u32;
		let quiet =
			engine.active_voice_count() == 0 && scratch.iter().all(|sample| sample.abs() < SILENCE);
		tail.quiet = if quiet { tail.quiet + frames } else { 0 };
		tail.left = tail.left.saturating_sub(frames);
		if tail.left == 0 || tail.quiet >= tail.quiet_enough {
			self.tail = None;
		}
	}

	#[cfg(test)]
	pub fn has_tail(&self) -> bool {
		self.tail.is_some()
	}
}

/// Ends every note of the Rev2, lifts the pedal, rests the wheels and stops the
/// sequencers.
fn let_go(engine: &mut Engine) {
	for message in [
		ControlMessage::AllNotesOff,
		ControlMessage::SustainPedal { pressed: false },
		ControlMessage::PitchBend { value: 0.0 },
		ControlMessage::ModWheel { value: 0.0 },
		ControlMessage::Pressure { value: 0.0 },
	] {
		engine.handle_control(message);
	}
	for layer in [LayerId::A, LayerId::B] {
		engine.handle_control(ControlMessage::RunSequencer {
			target: LayerTarget::Explicit(layer.into()),
			command: TransportCommand::Stop,
		});
	}
}
