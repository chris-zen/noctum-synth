//! Where a worker runs and at which priority: CPU affinity and `SCHED_FIFO`
//! on Linux. Elsewhere both are reported as unsupported and the worker runs
//! as the system schedules it.
//!
//! Memory locking (`mlockall`) is process-wide: the host does it once, on its
//! own audio thread.

use std::io;

/// What became of one request made for a worker.
#[derive(Debug)]
pub enum Setup<T> {
    /// The configuration did not ask for it.
    NotRequested,
    Applied(T),
    /// Asked for and refused (no permission, no such core, or not supported
    /// on this system). The worker runs anyway.
    Refused(T, io::Error),
}

impl<T> Setup<T> {
    fn from_result(value: T, result: io::Result<()>) -> Self {
        match result {
            Ok(()) => Self::Applied(value),
            Err(error) => Self::Refused(value, error),
        }
    }

    pub fn is_refused(&self) -> bool {
        matches!(self, Self::Refused(..))
    }
}

/// How one worker's thread was set up.
#[derive(Debug)]
pub struct WorkerReport {
    /// Worker number, from 0; the conductor is not a worker.
    pub index: usize,
    /// The core the worker is pinned to.
    pub cpu: Setup<usize>,
    /// The worker's `SCHED_FIFO` priority.
    pub realtime_priority: Setup<i32>,
}

impl WorkerReport {
    /// Applies `cpu` and `priority` to the calling thread, worker `index`.
    pub(crate) fn apply(index: usize, cpu: Option<usize>, priority: Option<i32>) -> Self {
        Self {
            index,
            cpu: cpu.map_or(Setup::NotRequested, |cpu| {
                Setup::from_result(cpu, pin_current_thread(cpu))
            }),
            realtime_priority: priority.map_or(Setup::NotRequested, |priority| {
                Setup::from_result(priority, make_current_thread_realtime(priority))
            }),
        }
    }
}

/// Keeps the calling thread on core `cpu`.
pub fn pin_current_thread(cpu: usize) -> io::Result<()> {
    imp::pin(cpu)
}

/// Gives the calling thread `SCHED_FIFO` at `priority`.
pub fn make_current_thread_realtime(priority: i32) -> io::Result<()> {
    imp::realtime(priority)
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io;

    pub fn pin(cpu: usize) -> io::Result<()> {
        let bits = 8 * std::mem::size_of::<libc::cpu_set_t>();
        if cpu >= bits {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("core {cpu} is past the {bits} a CPU set holds"),
            ));
        }
        // SAFETY: `set` is a zeroed `cpu_set_t` that the CPU_* helpers fill
        // in, `cpu` is within it; 0 is the calling thread.
        let result = unsafe {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_ZERO(&mut set);
            libc::CPU_SET(cpu, &mut set);
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set)
        };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn realtime(priority: i32) -> io::Result<()> {
        let parameters = libc::sched_param {
            sched_priority: priority,
        };
        // SAFETY: `parameters` is a live, initialised `sched_param`; 0 is the
        // calling thread.
        if unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &parameters) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use std::io;

    pub fn pin(_cpu: usize) -> io::Result<()> {
        Err(unsupported())
    }

    pub fn realtime(_priority: i32) -> io::Result<()> {
        Err(unsupported())
    }

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "core pinning and SCHED_FIFO are Linux only",
        )
    }
}
