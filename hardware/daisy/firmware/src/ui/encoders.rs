//! The five EC11 encoders: quadrature decoding and push debouncing.
//!
//! Every pin has its internal pull-up and is pulled to ground by the encoder, so
//! unconnected pins read high and report nothing.
//!
//! | Encoder | A | B | Push |
//! | --- | --- | --- | --- |
//! | Value 1 to 4 | D15, D18, D21, D24 | D16, D19, D22, D25 | D17, D20, D23, D26 |
//! | Control | D27 | D28 | D0 |

#[cfg(all(target_arch = "arm", feature = "screen"))]
use embassy_stm32::gpio;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
#[cfg(all(target_arch = "arm", feature = "screen"))]
use embassy_time::{Duration, Ticker};

#[cfg(all(target_arch = "arm", feature = "screen"))]
use synth_prophet_rev2_panel::encoders::{Decoder, PINS, SAMPLE_PERIOD_MILLIS};
use synth_prophet_rev2_panel::ui::nav::Input;

/// What the encoders did and the screen has not read yet.
pub type InputQueue = Channel<CriticalSectionRawMutex, Input, 32>;

/// Samples the pins, which are in the order [`Decoder::sample`] takes them. Run
/// it above the screen task, so that drawing never loses a step.
#[cfg(all(target_arch = "arm", feature = "screen"))]
#[embassy_executor::task]
pub async fn run_task(pins: [gpio::Input<'static>; PINS], inputs: &'static InputQueue) -> ! {
    let mut decoder = Decoder::default();
    let mut ticker = Ticker::every(Duration::from_millis(SAMPLE_PERIOD_MILLIS));
    loop {
        ticker.next().await;
        let levels = core::array::from_fn(|n| pins[n].is_high());
        // A screen that has fallen this far behind may lose a step.
        decoder.sample(levels, |input| {
            let _ = inputs.try_send(input);
        });
    }
}
