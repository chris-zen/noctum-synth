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

use synth_desktop_chimera as chimera;
use synth_desktop_core::{
    audio::{AudioConfig, AudioManager, RenderSetup},
    render::{self, Render, RenderBridge},
};
use synth_desktop_prophet_rev2 as rev2;

use crate::instrument::InstrumentKind;

#[cfg(test)]
use synth_desktop_core::render::HostRenderer;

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
    Rev2(rev2::EngineOptions),
    Chimera,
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
    pub rev2: rev2::SynthEngineBridge,
    pub chimera: chimera::EngineBridge,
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
            rev2: self.rev2.rebind(),
            chimera: self.chimera.rebind(),
            built: self.built.clone(),
        }
    }
}

/// The audio thread's side of [`EngineLinks`], for one session.
struct EngineEnds {
    rev2: rev2::SynthEngineAudio,
    chimera: chimera::EngineAudio,
    built: Arc<Mutex<Option<InstrumentKind>>>,
}

impl EngineEnds {
    fn build(self, setup: &RenderSetup, options: &RenderOptions) -> Result<Renderer, String> {
        let (kind, renderer) = match options {
            RenderOptions::Rev2(options) => {
                let renderer = rev2::Renderer::new(self.rev2, setup, options)?;
                (InstrumentKind::Rev2, Renderer::Rev2(renderer))
            }
            RenderOptions::Chimera => {
                let renderer = chimera::Renderer::new(self.chimera, setup)?;
                (InstrumentKind::Chimera, Renderer::Chimera(renderer))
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
    Rev2(rev2::Renderer),
    Chimera(chimera::Renderer),
}

impl Render for Renderer {
    fn prepare(&mut self, frames: usize) {
        match self {
            Self::Rev2(renderer) => renderer.prepare(frames),
            Self::Chimera(renderer) => renderer.prepare(frames),
        }
    }

    fn render(&mut self, mix: &mut [f32], channels: usize) {
        match self {
            Self::Rev2(renderer) => renderer.render(mix, channels),
            Self::Chimera(renderer) => renderer.render(mix, channels),
        }
    }

    fn finish(&mut self) {
        match self {
            Self::Rev2(renderer) => renderer.finish(),
            Self::Chimera(renderer) => renderer.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use synth_desktop_chimera::{self as chimera, Chimera};
    use synth_desktop_core::{
        audio::AudioBuffers,
        computer_keyboard::KeyboardNote,
        config::{DesktopSettings, SettingsFile},
        host::{HostState, NewSession},
        render::{HostRenderer, RenderBridge},
    };
    use synth_desktop_prophet_rev2::{self as rev2, Rev2};

    use crate::{
        engine::{EngineLinks, Renderer, start_offline},
        instrument::Instrument,
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    #[test]
    fn the_engine_built_for_an_instrument_plays_its_notes() {
        let dir = tempfile::tempdir().unwrap();
        let links = EngineLinks::default();
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        let host = HostState::new(desktop);
        let config = rev2::load_config(dir.path()).unwrap();
        let rev2 = Rev2::new(links.rev2.clone(), config, &host);
        let config = chimera::load_config(dir.path()).unwrap();
        let chimera = Chimera::new(links.chimera.clone(), config, &host);
        let bridge = RenderBridge::new();

        for mut instrument in [
            Instrument::Rev2(Box::new(rev2)),
            Instrument::Chimera(Box::new(chimera)),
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
                    note: 60,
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
