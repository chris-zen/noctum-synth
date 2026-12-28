//! Where a worker runs and at which priority: CPU affinity and `SCHED_FIFO`
//! on Linux. Elsewhere both are reported as unsupported and the worker runs
//! as the system schedules it, unless it follows a conductor with a macOS time
//! constraint ([`crate::WorkerPool::follow_conductor`]).
//!
//! Memory locking (`mlockall`) is process-wide: the host does it once, on its
//! own audio thread.

use std::{io, thread::JoinHandle};

use crate::workgroup::{Membership, Workgroup};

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
    /// Whether the worker is in the conductor's macOS workgroup.
    pub workgroup: Setup<()>,
}

impl WorkerReport {
    /// Applies `cpu`, `priority` and `workgroup` to the calling thread, worker
    /// `index`. The thread is in the workgroup as long as the membership lives.
    pub(crate) fn apply(
        index: usize,
        cpu: Option<usize>,
        priority: Option<i32>,
        workgroup: Option<Workgroup>,
    ) -> (Self, Option<Membership>) {
        let (workgroup, membership) = match workgroup.map(|workgroup| workgroup.join()) {
            None => (Setup::NotRequested, None),
            Some(Ok(membership)) => (Setup::Applied(()), Some(membership)),
            Some(Err(error)) => (Setup::Refused((), error), None),
        };
        let report = Self {
            index,
            cpu: cpu.map_or(Setup::NotRequested, |cpu| {
                Setup::from_result(cpu, pin_current_thread(cpu))
            }),
            realtime_priority: priority.map_or(Setup::NotRequested, |priority| {
                Setup::from_result(priority, make_current_thread_realtime(priority))
            }),
            workgroup,
        };
        (report, membership)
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

/// Copies the calling thread's time constraint to `workers`. False when it has
/// none, or the system has no such thing.
pub(crate) fn follow_current_thread(workers: &[JoinHandle<()>]) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    return time_constraint::copy_to(workers);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = workers;
        Ok(false)
    }
}

#[cfg(target_os = "macos")]
mod time_constraint {
    use std::{io, os::unix::thread::JoinHandleExt, thread::JoinHandle};

    use libc::{
        THREAD_TIME_CONSTRAINT_POLICY, THREAD_TIME_CONSTRAINT_POLICY_COUNT, pthread_mach_thread_np,
        pthread_self, pthread_t, thread_policy_get, thread_policy_set, thread_policy_t,
        thread_time_constraint_policy,
    };

    pub fn copy_to(workers: &[JoinHandle<()>]) -> io::Result<bool> {
        // SAFETY: always valid for the calling thread.
        let Some(mut policy) = of_thread(unsafe { pthread_self() })? else {
            return Ok(false);
        };
        for worker in workers {
            set(worker.as_pthread_t(), &mut policy)?;
        }
        Ok(!workers.is_empty())
    }

    fn set(thread: pthread_t, policy: &mut thread_time_constraint_policy) -> io::Result<()> {
        // SAFETY: the caller's handle keeps the thread's pthread alive, and
        // `policy` is of the size the count says.
        check(unsafe {
            thread_policy_set(
                pthread_mach_thread_np(thread),
                THREAD_TIME_CONSTRAINT_POLICY as u32,
                (policy as *mut thread_time_constraint_policy).cast(),
                THREAD_TIME_CONSTRAINT_POLICY_COUNT,
            )
        })
    }

    /// The time constraint of `thread`; `None` for an ordinary thread.
    fn of_thread(thread: pthread_t) -> io::Result<Option<thread_time_constraint_policy>> {
        let mut policy = thread_time_constraint_policy {
            period: 0,
            computation: 0,
            constraint: 0,
            preemptible: 0,
        };
        let mut count = THREAD_TIME_CONSTRAINT_POLICY_COUNT;
        // The kernel sets this when the thread has no constraint of its own.
        let mut is_default = 0;
        // SAFETY: `policy` has room for the `count` words asked for, and the
        // caller's handle keeps the thread's pthread alive.
        check(unsafe {
            thread_policy_get(
                pthread_mach_thread_np(thread),
                THREAD_TIME_CONSTRAINT_POLICY as u32,
                (&raw mut policy) as thread_policy_t,
                &mut count,
                &mut is_default,
            )
        })?;
        Ok((is_default == 0).then_some(policy))
    }

    fn check(result: libc::kern_return_t) -> io::Result<()> {
        if result == libc::KERN_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::other(format!("Mach error {result}")))
        }
    }

    #[cfg(all(test, not(loom)))]
    mod tests {
        use std::{os::unix::thread::JoinHandleExt, sync::mpsc, thread};

        use libc::{pthread_self, thread_time_constraint_policy};

        use crate::thread_setup::time_constraint::{copy_to, of_thread, set};

        #[test]
        fn workers_take_the_constraint_of_a_real_time_caller_only() {
            // On a thread of its own, which stays real-time until it ends.
            let caller = thread::spawn(|| {
                let (stop, wait) = mpsc::channel::<()>();
                let worker = [thread::spawn(move || {
                    // Ends when `stop` is dropped.
                    let _ = wait.recv();
                })];
                assert!(!copy_to(&worker).unwrap());
                assert!(of_thread(worker[0].as_pthread_t()).unwrap().is_none());

                let mut policy = thread_time_constraint_policy {
                    period: 480_000,
                    computation: 72_000,
                    constraint: 240_000,
                    preemptible: 1,
                };
                set(unsafe { pthread_self() }, &mut policy).unwrap();
                assert!(copy_to(&worker).unwrap());
                let copied = of_thread(worker[0].as_pthread_t()).unwrap().unwrap();
                // The system may grant another computation time than asked for.
                let own = of_thread(unsafe { pthread_self() }).unwrap().unwrap();
                assert_eq!(copied.period, own.period);
                assert_eq!(copied.computation, own.computation);
                assert_eq!(copied.constraint, own.constraint);

                drop(stop);
                for worker in worker {
                    worker.join().unwrap();
                }
            });
            caller.join().unwrap();
        }
    }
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
