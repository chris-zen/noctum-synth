//! The input thread: reads the encoder lines every millisecond and turns them
//! into the panel's inputs.

use std::{
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use noctum_hesper_panel::{
    encoders::{Decoder, PINS, SAMPLE_PERIOD_MILLIS},
    ui::nav::Input,
};

use crate::devices::gpio::InputLines;

const PERIOD: Duration = Duration::from_millis(SAMPLE_PERIOD_MILLIS);
/// Priority of the thread when the system lets it. It sleeps between samples
/// and takes little time, so a busy audio or screen thread does not make turns
/// get missed.
#[cfg(target_os = "linux")]
const REALTIME_PRIORITY: libc::c_int = 20;
/// Failed reads in a row before the thread gives up.
const MAX_READ_FAILURES: u32 = 100;

/// Samples the lines until the receiver is gone.
pub fn run(lines: InputLines, reversed: bool, inputs: Sender<Input>) {
    try_realtime();
    let mut decoder = Decoder::default();
    let mut failures = 0;
    let mut next = Instant::now();
    loop {
        match lines.read(PINS) {
            Ok(bits) => {
                failures = 0;
                let mut stop = false;
                decoder.sample(levels(bits, reversed), |input| {
                    stop |= inputs.send(input).is_err();
                });
                if stop {
                    return;
                }
            }
            Err(error) => {
                failures += 1;
                if failures >= MAX_READ_FAILURES {
                    eprintln!("noctum: panel inputs stopped: {error}");
                    return;
                }
            }
        }
        next += PERIOD;
        pause_until(next);
    }
}

/// The level of each line, `true` for high. With `reversed`, A and B of every
/// encoder trade places, which turns the direction round.
pub fn levels(bits: u64, reversed: bool) -> [bool; PINS] {
    let mut levels: [bool; PINS] = std::array::from_fn(|line| bits >> line & 1 == 1);
    if reversed {
        for encoder in levels.chunks_exact_mut(3) {
            encoder.swap(0, 1);
        }
    }
    levels
}

/// Sleeps to `deadline`. A late thread catches up instead of drifting.
fn pause_until(deadline: Instant) {
    let now = Instant::now();
    match deadline.checked_duration_since(now) {
        Some(wait) => thread::sleep(wait),
        None => {
            // Far behind (suspended, or the system is overloaded): do not try to
            // replay every missed sample.
            if now.duration_since(deadline) > PERIOD * 50 {
                thread::sleep(Duration::from_micros(100));
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn try_realtime() {
    let parameters = libc::sched_param {
        sched_priority: REALTIME_PRIORITY,
    };
    // SAFETY: `parameters` is a live, initialised `sched_param`; 0 is the calling
    // thread.
    let result = unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &parameters) };
    if result != 0 {
        eprintln!(
            "noctum: panel inputs run at normal priority: {}",
            std::io::Error::last_os_error()
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn try_realtime() {}

#[cfg(test)]
mod tests {
    use noctum_hesper_panel::encoders::PINS;

    use crate::panel::inputs::levels;

    #[test]
    fn bit_n_is_line_n() {
        let levels = levels(0b101, false);
        assert!(levels[0] && !levels[1] && levels[2]);
        assert!(levels[3..].iter().all(|&level| !level));
        assert_eq!(levels.len(), PINS);
    }

    #[test]
    fn reversing_trades_a_and_b_of_each_encoder_only() {
        // Encoder 1: A high, B low, push low. Encoder 2: A low, B high, push high.
        let levels = levels(0b110_001, true);
        assert_eq!(levels[..6], [false, true, false, true, false, true]);
    }
}
