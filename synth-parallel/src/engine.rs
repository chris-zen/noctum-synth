//! An engine and the pool that renders it.

use std::{
    io,
    ops::{Deref, DerefMut},
};

use synth_core::jobs::PhasedEngine;

use crate::pool::{PoolConfig, WorkerPool};

/// An engine whose render runs on a [`WorkerPool`].
///
/// It derefs to the engine, so control calls (notes, parameters, patches) are
/// made on it as on the engine itself; they run on the calling thread while
/// the workers wait. [`Self::process_interleaved`] renders with the pool. The
/// output is bit for bit the engine's own, whatever the thread count.
pub struct ParallelEngine<E> {
    engine: E,
    pool: WorkerPool,
}

impl<E: PhasedEngine> ParallelEngine<E> {
    /// Starts the pool's workers for `engine`. With one thread none starts,
    /// and every job runs on the caller, in order.
    pub fn new(engine: E, config: &PoolConfig) -> io::Result<Self> {
        Ok(Self {
            engine,
            pool: WorkerPool::new(config)?,
        })
    }

    /// Renders interleaved audio with `channels` samples per frame, as the
    /// engine's `process_interleaved` does.
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        self.engine
            .process_interleaved_with_jobs(buffer, channels, &mut self.pool);
    }

    /// The pool: its thread count and how each worker was set up.
    pub fn pool(&self) -> &WorkerPool {
        &self.pool
    }

    /// Stops the workers and gives the engine back.
    pub fn into_engine(self) -> E {
        self.engine
    }
}

impl<E> Deref for ParallelEngine<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.engine
    }
}

impl<E> DerefMut for ParallelEngine<E> {
    fn deref_mut(&mut self) -> &mut E {
        &mut self.engine
    }
}
