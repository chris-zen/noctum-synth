//! How many threads render the synth, live and offline.

use std::{num::NonZero, thread::available_parallelism};

use serde::{Deserialize, Serialize};

use synth_core::VOICE_PACKS;
use synth_desktop_core::audio::log_audio;
use synth_parallel::{PoolConfig, Setup, WorkerPool, Workgroup};

/// Cores the automatic choice leaves to the UI and the system.
const RESERVED_CORES: usize = 2;
/// Most threads the setting offers: a chain for each voice block and for each
/// layer's effects.
const MAX_THREADS: usize = VOICE_PACKS + 2;

/// The user's choice of rendering threads, the audio callback's included.
/// `null` in the settings file is the automatic choice, 1 the serial render.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RenderThreads(Option<usize>);

impl RenderThreads {
    pub const AUTO: Self = Self(None);

    pub const fn fixed(threads: usize) -> Self {
        Self(Some(threads))
    }

    /// What this machine can be asked for, the automatic choice first.
    pub fn choices() -> impl Iterator<Item = Self> {
        std::iter::once(Self::AUTO).chain((1..=MAX_THREADS.min(cores())).map(Self::fixed))
    }

    pub fn label(self) -> String {
        match self.0 {
            None => "Auto".to_owned(),
            Some(1) => "1 (serial)".to_owned(),
            Some(threads) => threads.to_string(),
        }
    }

    /// Starts the pool of the audio callback, whose thread is in `workgroup`.
    ///
    /// The automatic choice needs that workgroup. Workers outside it may run on
    /// cores slower than the callback's, and the callback, which waits for
    /// them, then takes longer than it would alone.
    pub fn start_live_pool(self, workgroup: Option<Workgroup>) -> Result<WorkerPool, String> {
        if self == Self::AUTO && workgroup.is_none() {
            return start_pool(1, None);
        }
        let pool = start_pool(self.count_on(cores()), workgroup)?;
        let outside = pool
            .reports()
            .iter()
            .find_map(|report| match &report.workgroup {
                Setup::Refused((), error) => Some(error),
                _ => None,
            });
        if let Some(error) = outside {
            log_audio(format!(
                "Render threads are outside the audio workgroup: {error}"
            ));
            if self == Self::AUTO {
                return start_pool(1, None);
            }
        }
        Ok(pool)
    }

    /// Starts the pool of an offline render, which has no deadline.
    pub fn start_offline_pool(self) -> Result<WorkerPool, String> {
        start_pool(self.count_on(cores()), None)
    }

    fn count_on(self, cores: usize) -> usize {
        match self.0 {
            None => automatic(cores),
            Some(threads) => threads.clamp(1, MAX_THREADS.min(cores.max(1))),
        }
    }
}

/// Starts `threads - 1` workers, or none when they do not start.
fn start_pool(threads: usize, workgroup: Option<Workgroup>) -> Result<WorkerPool, String> {
    let config = PoolConfig {
        workgroup,
        ..PoolConfig::with_threads(threads)
    };
    WorkerPool::new(&config)
        .or_else(|error| {
            log_audio(format!(
                "Could not start {threads} render threads ({error}); rendering on one"
            ));
            WorkerPool::new(&PoolConfig::with_threads(1))
        })
        .map_err(|error| format!("Could not start the render pool: {error}"))
}

/// A thread for each voice block and one for the effects beside them; a fourth
/// gained nothing in measurements.
fn automatic(cores: usize) -> usize {
    cores
        .saturating_sub(RESERVED_CORES)
        .clamp(1, VOICE_PACKS + 1)
}

fn cores() -> usize {
    available_parallelism().map_or(1, NonZero::get)
}

#[cfg(test)]
mod tests {
    use synth_core::VOICE_PACKS;

    use crate::render_threads::{MAX_THREADS, RenderThreads, cores};

    #[test]
    fn automatic_choice_leaves_cores_free_and_stops_at_the_voice_blocks() {
        for (cores, threads) in [
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 2),
            (64, VOICE_PACKS + 1),
        ] {
            assert_eq!(RenderThreads::AUTO.count_on(cores), threads, "{cores}");
        }
    }

    #[test]
    fn the_callback_renders_alone_by_default_without_a_workgroup() {
        let live = RenderThreads::AUTO.start_live_pool(None).unwrap();
        assert_eq!(live.threads(), 1);
        let chosen = RenderThreads::fixed(2);
        assert_eq!(
            chosen.start_live_pool(None).unwrap().threads(),
            chosen.count_on(cores())
        );
    }

    #[test]
    fn a_fixed_choice_is_kept_within_the_machine() {
        assert_eq!(RenderThreads::fixed(1).count_on(8), 1);
        assert_eq!(RenderThreads::fixed(0).count_on(8), 1);
        assert_eq!(RenderThreads::fixed(4).count_on(2), 2);
        assert_eq!(RenderThreads::fixed(99).count_on(64), MAX_THREADS);
    }

    #[test]
    fn the_setting_is_saved_as_a_number_or_null() {
        let json = |threads| serde_json::to_string::<RenderThreads>(&threads).unwrap();
        assert_eq!(json(RenderThreads::AUTO), "null");
        assert_eq!(json(RenderThreads::fixed(1)), "1");
        assert_eq!(
            serde_json::from_str::<RenderThreads>("3").unwrap(),
            RenderThreads::fixed(3)
        );
    }
}
