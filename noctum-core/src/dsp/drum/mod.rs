//! Drums, each struck once at a time.
//!
//! There are three kinds. The analog ones ([`Kick`], [`Snare`], [`Clap`], [`Hat`],
//! [`Tom`], [`Bell`]) are oscillators and filtered noise under envelopes: each value
//! is one hit, which is made, played and dropped. A [`DrumBody`] is a skin, a bar or a
//! plate that rings by its modes and stays between blows, so a blow finds it as the
//! one before left it. A [`ParticleCloud`] answers a hit with many short sounds.
//!
//! Settings are in hertz and seconds and sound alike at every sample rate. A time is
//! that in which something falls to 1/e, unless it says otherwise. What velocity and
//! the knobs of an instrument do to the settings is up to the instrument.

mod bell;
mod body;
mod clap;
mod cloud;
mod coupler;
mod hat;
mod kick;
mod parts;
mod snare;
mod tom;

pub use bell::{Bell, BellSettings};
pub use body::{BodyObject, BodySettings, DrumBody, LooseParts};
pub use clap::{Clap, ClapSettings, MAX_CLAP_HANDS};
pub use cloud::{CloudSettings, CloudTiming, ParticleCloud, ParticleKind, Shell};
pub use coupler::{Coupler, MAX_COUPLED, couple};
pub use hat::{Hat, HatSettings};
pub use kick::{Kick, KickSettings};
pub use snare::{Snare, SnareSettings};
pub use tom::{Tom, TomSettings};
