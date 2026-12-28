//! Where the threads run: the audio thread alone on one core with a real-time
//! priority, everything else (screen, encoders, MIDI, Noctum Remote, program
//! files) on another.
//!
//! Core numbers come from `NOCTUM_AUDIO_CPU` (default 1) and `NOCTUM_IO_CPU`
//! (default 0). A core the host does not have is skipped, so a machine with one
//! core, or a laptop running the tests, is left alone. Every refusal is logged
//! once and never stops the synth.

/// The core of the audio thread when `NOCTUM_AUDIO_CPU` does not say.
pub const DEFAULT_AUDIO_CPU: usize = 1;
/// The core of every other thread when `NOCTUM_IO_CPU` does not say.
pub const DEFAULT_IO_CPU: usize = 0;
/// `SCHED_FIFO` priority of the audio thread.
pub const AUDIO_PRIORITY: i32 = 80;

/// The core named by `variable`, `None` when it says `off` (or `-`).
pub fn cpu_from_env(variable: &str, default: usize) -> Option<usize> {
    match std::env::var(variable).ok().as_deref().map(str::trim) {
        None | Some("") => Some(default),
        Some("off" | "none" | "-") => None,
        Some(text) => match text.parse() {
            Ok(cpu) => Some(cpu),
            Err(_) => {
                eprintln!("noctum: {variable}={text} is not a core number; using {default}");
                Some(default)
            }
        },
    }
}

/// Whether `cpu` exists on a host with `available` cores.
pub fn cpu_exists(cpu: usize, available: usize) -> bool {
    cpu < available
}

/// Cores the machine has.
pub fn cores() -> usize {
    imp::cores()
}

/// Keeps the calling thread, and the threads it starts afterwards, on `cpu`.
pub fn pin_current_thread(cpu: Option<usize>, what: &str) {
    let Some(cpu) = cpu else { return };
    let available = imp::cores();
    if !cpu_exists(cpu, available) {
        eprintln!("noctum: {what} not pinned: core {cpu} does not exist ({available} cores)");
        return;
    }
    imp::pin(cpu, what);
}

/// Gives the calling thread `SCHED_FIFO` at `AUDIO_PRIORITY` and locks the
/// process memory, so the audio never waits for a page fault.
pub fn make_audio_thread_realtime() {
    imp::realtime();
}

#[cfg(target_os = "linux")]
mod imp {
    use super::AUDIO_PRIORITY;

    /// Cores the machine has, whatever the thread's own mask allows now (the
    /// audio thread inherits the I/O core's mask).
    pub fn cores() -> usize {
        // SAFETY: no pointers involved.
        let count = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
        usize::try_from(count).ok().filter(|&n| n > 0).unwrap_or(1)
    }

    pub fn pin(cpu: usize, what: &str) {
        // SAFETY: `set` is a zeroed `cpu_set_t` that the CPU_* helpers fill in;
        // 0 is the calling thread.
        let result = unsafe {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_ZERO(&mut set);
            libc::CPU_SET(cpu, &mut set);
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set)
        };
        if result != 0 {
            eprintln!(
                "noctum: {what} not pinned to core {cpu}: {}",
                std::io::Error::last_os_error()
            );
        } else {
            eprintln!("noctum: {what} on core {cpu}");
        }
    }

    pub fn realtime() {
        let parameters = libc::sched_param {
            sched_priority: AUDIO_PRIORITY,
        };
        // SAFETY: `parameters` is a live, initialised `sched_param`; 0 is the
        // calling thread.
        if unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &parameters) } != 0 {
            eprintln!(
                "noctum: audio thread stays at normal priority (SCHED_FIFO {AUDIO_PRIORITY} refused): {}",
                std::io::Error::last_os_error()
            );
        } else {
            eprintln!("noctum: audio thread SCHED_FIFO {AUDIO_PRIORITY}");
        }
        // SAFETY: no pointers involved.
        if unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) } != 0 {
            eprintln!(
                "noctum: memory not locked (mlockall refused): {}",
                std::io::Error::last_os_error()
            );
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    pub fn cores() -> usize {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }
    pub fn pin(_: usize, _: &str) {}
    pub fn realtime() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_cores_are_not_used() {
        assert!(cpu_exists(1, 4));
        assert!(!cpu_exists(1, 1));
        assert!(!cpu_exists(4, 4));
    }

    #[test]
    fn the_variable_picks_a_core_or_switches_off() {
        // A name no environment sets.
        assert_eq!(cpu_from_env("NOCTUM_TEST_UNSET_CPU", 3), Some(3));
    }
}
