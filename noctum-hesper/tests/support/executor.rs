//! Who renders a golden case: the engine's own `process_interleaved`, or a
//! `noctum-parallel` pool with a thread count and a slice cap. The parallel
//! output must match the same checksums as the serial one, bit for bit.

use std::ops::{Deref, DerefMut};

use noctum_hesper::instrument::SynthEngineWithMemory;
#[cfg(feature = "render-phases")]
use noctum_parallel::{ParallelEngine, PoolConfig};

/// Thread counts and slice caps of the parallel gate.
#[cfg(feature = "render-phases")]
pub const GATE_THREADS: [usize; 4] = [1, 2, 3, 4];
#[cfg(feature = "render-phases")]
pub const GATE_SLICE_FRAMES: [usize; 4] = [16, 32, 128, 512];
/// The combinations an unoptimised build runs, unless
/// `NOCTUM_PARALLEL_GATE=full`: the most threads with the shortest slices,
/// and the Mini's three threads with the default slices.
#[cfg(feature = "render-phases")]
const DEBUG_GATE: [(usize, usize); 2] = [(4, 16), (3, 32)];

/// How cases render.
#[derive(Clone, Copy, Debug)]
pub enum Executor {
    /// `process_interleaved`, with the engine's default slice cap.
    Serial,
    /// A `ParallelEngine` of `threads` threads and slices of at most
    /// `slice_frames` frames.
    #[cfg(feature = "render-phases")]
    Parallel { threads: usize, slice_frames: usize },
}

impl Executor {
    /// The combinations of the parallel gate: every thread count with every
    /// slice cap in an optimised build or with `NOCTUM_PARALLEL_GATE=full`,
    /// two of them otherwise (the test matrix runs unoptimised).
    #[cfg(feature = "render-phases")]
    pub fn gate() -> Vec<Self> {
        let full = !cfg!(debug_assertions)
            || std::env::var("NOCTUM_PARALLEL_GATE").is_ok_and(|value| value == "full");
        let combinations: Vec<(usize, usize)> = if full {
            GATE_THREADS
                .into_iter()
                .flat_map(|threads| GATE_SLICE_FRAMES.map(|frames| (threads, frames)))
                .collect()
        } else {
            DEBUG_GATE.to_vec()
        };
        combinations
            .into_iter()
            .map(|(threads, slice_frames)| Self::Parallel {
                threads,
                slice_frames,
            })
            .collect()
    }

    pub fn label(self) -> String {
        match self {
            Self::Serial => "serial".to_owned(),
            #[cfg(feature = "render-phases")]
            Self::Parallel {
                threads,
                slice_frames,
            } => format!("{threads} threads, slices of {slice_frames} frames"),
        }
    }

    /// The engine, ready to render as this executor does.
    pub fn wrap<Memory, const PACKS: usize, const LAYERS: usize>(
        self,
        engine: SynthEngineWithMemory<Memory, PACKS, LAYERS>,
    ) -> Renderer<SynthEngineWithMemory<Memory, PACKS, LAYERS>>
    where
        Memory: AsRef<[f32]> + AsMut<[f32]>,
    {
        match self {
            Self::Serial => Renderer::Serial(engine),
            #[cfg(feature = "render-phases")]
            Self::Parallel {
                threads,
                slice_frames,
            } => {
                let mut engine = engine;
                engine.set_slice_frames(slice_frames);
                let engine = ParallelEngine::new(engine, &PoolConfig::with_threads(threads))
                    .expect("start the worker pool");
                assert_eq!(engine.pool().threads(), threads.max(1));
                Renderer::Parallel(engine)
            }
        }
    }
}

/// An engine and how it renders. It derefs to the engine for control calls.
pub enum Renderer<E> {
    Serial(E),
    #[cfg(feature = "render-phases")]
    Parallel(ParallelEngine<E>),
}

impl<Memory, const PACKS: usize, const LAYERS: usize>
    Renderer<SynthEngineWithMemory<Memory, PACKS, LAYERS>>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
{
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        match self {
            Self::Serial(engine) => engine.process_interleaved(buffer, channels),
            #[cfg(feature = "render-phases")]
            Self::Parallel(engine) => engine.process_interleaved(buffer, channels),
        }
    }
}

impl<E> Deref for Renderer<E> {
    type Target = E;

    fn deref(&self) -> &E {
        match self {
            Self::Serial(engine) => engine,
            #[cfg(feature = "render-phases")]
            Self::Parallel(engine) => engine,
        }
    }
}

impl<E> DerefMut for Renderer<E> {
    fn deref_mut(&mut self) -> &mut E {
        match self {
            Self::Serial(engine) => engine,
            #[cfg(feature = "render-phases")]
            Self::Parallel(engine) => engine,
        }
    }
}
