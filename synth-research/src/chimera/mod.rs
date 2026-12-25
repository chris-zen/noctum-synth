//! Offline prototype of the Chimera voice: an exciter engine into a body
//! (resonator) engine, each set by three macros from 0 to 1. Mono, scalar,
//! not tuned for cost.

mod exciter;
mod modal;
mod string;

#[cfg(test)]
mod tests;

pub use exciter::ExciterKind;

use synth_core::math::F32;

use crate::chimera::{exciter::Exciter, modal::Modal, string::WaveguideString};

/// Samples between control updates while parameters move.
pub const CONTROL_PERIOD: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    /// The exciter alone, for comparison.
    Dry,
    String,
    Modal,
}

#[derive(Debug, Clone, Copy)]
pub struct Patch {
    pub exciter: ExciterKind,
    pub body: BodyKind,
    /// Exciter brightness.
    pub colour: f32,
    /// Saw: saw to triangle. Noise: sparse dust to white noise.
    pub shape: f32,
    /// From a short burst (pluck, strike) to a held sound (bow, blow).
    pub contour: f32,
    /// String: stiffness. Modal: string, bar, membrane, plate.
    pub structure: f32,
    pub brightness: f32,
    /// 0 rings for seconds, 1 is muted.
    pub damping: f32,
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            exciter: ExciterKind::Noise,
            body: BodyKind::String,
            colour: 0.7,
            shape: 1.0,
            contour: 0.1,
            structure: 0.0,
            brightness: 0.6,
            damping: 0.35,
        }
    }
}

/// What an exciter feeds a body for one sample. The two parts are apart
/// because a held input builds up in a resonator and a burst does not.
#[derive(Debug, Clone, Copy)]
struct Excitation {
    burst: f32,
    held: f32,
    /// A held periodic input builds up faster than noise does.
    periodic: bool,
}

pub struct Voice {
    patch: Patch,
    frequency: f32,
    released: bool,
    exciter: Exciter,
    string: WaveguideString,
    modal: Modal,
    dc_input: f32,
    dc_output: f32,
}

impl Voice {
    pub fn new(sample_rate: f32) -> Self {
        let mut voice = Self {
            patch: Patch::default(),
            frequency: 110.0,
            released: true,
            exciter: Exciter::new(sample_rate),
            string: WaveguideString::new(sample_rate),
            modal: Modal::new(sample_rate),
            dc_input: 0.0,
            dc_output: 0.0,
        };
        voice.update();
        voice
    }

    pub fn set_patch(&mut self, patch: Patch) {
        self.patch = patch;
        self.update();
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.frequency = 440.0 * F32((f32::from(note) - 69.0) / 12.0).exp2().0;
        self.released = false;
        self.update();
        self.exciter.trigger(velocity);
    }

    pub fn note_off(&mut self) {
        self.released = true;
        self.exciter.release();
        self.update();
    }

    pub fn render(&mut self) -> f32 {
        let excitation = self.exciter.next();
        let body = match self.patch.body {
            BodyKind::Dry => (excitation.burst + excitation.held) * 0.5,
            BodyKind::String => self.string.next(excitation),
            BodyKind::Modal => self.modal.next(excitation),
        };
        self.dc_output = body - self.dc_input + 0.999 * self.dc_output;
        self.dc_input = body;
        soft_clip(self.dc_output)
    }

    fn update(&mut self) {
        let patch = &self.patch;
        self.exciter.update(patch, self.frequency);
        match patch.body {
            BodyKind::Dry => {}
            BodyKind::String => self.string.update(patch, self.frequency, self.released),
            BodyKind::Modal => self.modal.update(patch, self.frequency, self.released),
        }
    }
}

/// Seconds for the body to fall by 60 dB.
fn ring_time(damping: f32, released: bool) -> f32 {
    let held = 12.0 * F32(0.05 / 12.0).powf(F32(damping.clamp(0.0, 1.0))).0;
    if released { held.min(0.4) } else { held }
}

/// Linear up to 0.8, then bends towards 1.6.
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let magnitude = x.abs();
    if magnitude <= KNEE {
        x
    } else {
        let over = (magnitude - KNEE) / KNEE;
        (KNEE + KNEE * over / (1.0 + over)).copysign(x)
    }
}
