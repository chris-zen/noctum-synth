//! The instruments' engines on the audio thread.
//!
//! One plays at a time: the audio configuration carries the options of one
//! instrument ([`RenderOptions`]), and each audio session builds that engine
//! ([`Renderer`]). To play another instrument, apply a configuration with its
//! options.
//!
//! Every instrument has queues of its own to its engine, made anew for each
//! session ([`EngineLinks`]). A session gets the ends of all of them and drops
//! those of the engines it does not build, so what is sent to an engine that
//! does not play is dropped instead of waited for.

use std::sync::Arc;

use parking_lot::Mutex;

use noctum_desktop_core::{
    audio::{AudioConfig, AudioManager, RenderSetup},
    render::{self, Render, RenderBridge},
};
use noctum_desktop_hesper as hesper;
use noctum_desktop_selkie as selkie;
use noctum_desktop_talos as talos;

use crate::instrument::InstrumentKind;

#[cfg(test)]
use noctum_desktop_core::render::HostRenderer;

/// Starts the audio thread. `host` and `links` get new queues whenever a session
/// starts, now and after each [`AudioManager::apply`].
pub fn start_audio(
    host: &RenderBridge,
    links: EngineLinks,
    initial: AudioConfig<RenderOptions>,
) -> AudioManager<RenderOptions> {
    render::start(
        host,
        links.rebind(),
        initial,
        move || links.rebind(),
        EngineEnds::build,
    )
}

/// Starts a session without a device: the test calls the renderer itself.
#[cfg(test)]
pub fn start_offline(
    host: &RenderBridge,
    links: &EngineLinks,
    sample_rate: f32,
    options: &RenderOptions,
) -> HostRenderer<Renderer> {
    let setup = RenderSetup {
        sample_rate,
        workgroup: None,
    };
    let renderer = links.rebind().build(&setup, options).unwrap();
    HostRenderer::new(host.rebind(), sample_rate, renderer)
}

/// Which engine to build, and its choices that need a new session.
#[derive(Clone)]
pub enum RenderOptions {
    Hesper(hesper::EngineOptions),
    Selkie,
    Talos,
}

/// `devices` with the engine to play on them.
pub fn audio_config(
    devices: &AudioConfig<()>,
    options: RenderOptions,
) -> AudioConfig<RenderOptions> {
    let devices = devices.clone();
    AudioConfig {
        output_device: devices.output_device,
        output_pair: devices.output_pair,
        input_device: devices.input_device,
        input_pair: devices.input_pair,
        sample_rate: devices.sample_rate,
        options,
    }
}

/// The UI's side of the queues to every engine, playing or not.
#[derive(Clone, Default)]
pub struct EngineLinks {
    pub hesper: hesper::SynthBridge,
    pub selkie: selkie::EngineBridge,
    pub talos: talos::EngineBridge,
    built: Arc<Mutex<Option<InstrumentKind>>>,
}

impl EngineLinks {
    /// The instrument whose engine was built last. That is the one of the present
    /// session, also when what was asked for failed and the audio went back to what
    /// played before.
    pub fn built(&self) -> Option<InstrumentKind> {
        *self.built.lock()
    }

    fn rebind(&self) -> EngineEnds {
        EngineEnds {
            hesper: self.hesper.rebind(),
            selkie: self.selkie.rebind(),
            talos: self.talos.rebind(),
            built: self.built.clone(),
        }
    }
}

/// The audio thread's side of [`EngineLinks`], for one session.
struct EngineEnds {
    hesper: hesper::SynthAudio,
    selkie: selkie::EngineAudio,
    talos: talos::EngineAudio,
    built: Arc<Mutex<Option<InstrumentKind>>>,
}

impl EngineEnds {
    fn build(self, setup: &RenderSetup, options: &RenderOptions) -> Result<Renderer, String> {
        let (kind, renderer) = match options {
            RenderOptions::Hesper(options) => {
                let renderer = hesper::Renderer::new(self.hesper, setup, options)?;
                (InstrumentKind::Hesper, Renderer::Hesper(renderer))
            }
            RenderOptions::Selkie => {
                let renderer = selkie::Renderer::new(self.selkie, setup)?;
                (InstrumentKind::Selkie, Renderer::Selkie(renderer))
            }
            RenderOptions::Talos => {
                let renderer = talos::Renderer::new(self.talos, setup)?;
                (InstrumentKind::Talos, Renderer::Talos(renderer))
            }
        };
        *self.built.lock() = Some(kind);
        Ok(renderer)
    }
}

/// The engine that plays. It adds one `match` to each of the three calls per
/// callback.
// There is one at a time, so the room that a small engine wastes does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Renderer {
    Hesper(hesper::Renderer),
    Selkie(selkie::Renderer),
    Talos(talos::Renderer),
}

impl Render for Renderer {
    fn prepare(&mut self, frames: usize) {
        match self {
            Self::Hesper(renderer) => renderer.prepare(frames),
            Self::Selkie(renderer) => renderer.prepare(frames),
            Self::Talos(renderer) => renderer.prepare(frames),
        }
    }

    fn render(&mut self, mix: &mut [f32], channels: usize) {
        match self {
            Self::Hesper(renderer) => renderer.render(mix, channels),
            Self::Selkie(renderer) => renderer.render(mix, channels),
            Self::Talos(renderer) => renderer.render(mix, channels),
        }
    }

    fn finish(&mut self) {
        match self {
            Self::Hesper(renderer) => renderer.finish(),
            Self::Selkie(renderer) => renderer.finish(),
            Self::Talos(renderer) => renderer.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use noctum_desktop_core::{
        audio::{AUDIO_THREAD_STACK_BYTES, AudioBuffers},
        computer_keyboard::KeyboardNote,
        config::{DesktopSettings, SettingsFile},
        host::{HostState, NewSession},
        render::{HostRenderer, RenderBridge},
    };
    use noctum_desktop_hesper::{self as hesper, Hesper};
    use noctum_desktop_selkie::{self as selkie, Selkie};
    use noctum_desktop_talos::{self as talos, Talos};

    use crate::{
        engine::{EngineLinks, Renderer, start_offline},
        instrument::Instrument,
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    /// The tests run with a larger stack than threads have by default, so this one
    /// takes that of the app.
    #[test]
    fn every_engine_fits_the_stack_of_the_audio_thread() {
        std::thread::Builder::new()
            .stack_size(AUDIO_THREAD_STACK_BYTES)
            .spawn(every_engine_plays)
            .unwrap()
            .join()
            .unwrap();
    }

    fn every_engine_plays() {
        let dir = tempfile::tempdir().unwrap();
        let links = EngineLinks::default();
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        let host = HostState::new(desktop);
        let config = hesper::load_config(dir.path()).unwrap();
        let hesper = Hesper::new(links.hesper.clone(), config, &host);
        let config = selkie::load_config(dir.path()).unwrap();
        let selkie = Selkie::new(links.selkie.clone(), config, &host);
        let config = talos::load_config(dir.path()).unwrap();
        let talos = Talos::new(links.talos.clone(), config, &host);
        let bridge = RenderBridge::new();

        for mut instrument in [
            Instrument::Hesper(Box::new(hesper)),
            Instrument::Selkie(Box::new(selkie)),
            Instrument::Talos(Box::new(talos)),
        ] {
            instrument.start(&host);
            // The second session plays on as the first did.
            for session in [NewSession::First, NewSession::Restarted] {
                let options = instrument.render_options();
                let mut renderer = start_offline(&bridge, &links, SAMPLE_RATE, &options);
                assert_eq!(links.built(), Some(instrument.kind()));
                instrument.audio_started(&host, session);
                assert_eq!(peak(&mut renderer), 0.0);
                instrument.note(KeyboardNote::On {
                    note: if instrument.info().pads > 0 { 0 } else { 60 },
                    velocity: 1.0,
                });
                assert!(peak(&mut renderer) > 0.01);
                instrument.stop_all();
            }
        }
    }

    /// The loudest sample of the next tenth of a second.
    fn peak(renderer: &mut HostRenderer<Renderer>) -> f32 {
        let mut output = vec![0.0; 960];
        (0..10).fold(0.0, |peak, _| {
            renderer.fill(&mut AudioBuffers::new(&mut output, 2, (0, 1), None));
            output.iter().fold(peak, |peak: f32, x| peak.max(x.abs()))
        })
    }
}
