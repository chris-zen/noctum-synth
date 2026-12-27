//! USB device support for Daisy applications.

pub mod audio;
pub mod midi;

pub use embassy_usb::driver::{Driver as UsbDriver, EndpointError};
pub use embassy_usb::{Builder, Config};

use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_usb::Handler;

use embassy_stm32::bind_interrupts;
use embassy_stm32::peripherals;
use embassy_stm32::usb::{self, Driver};

bind_interrupts!(struct Irqs {
    OTG_FS => audio::IsochronousInterruptObserver, usb::InterruptHandler<peripherals::USB_OTG_FS>, audio::IsochronousInterruptAcknowledger;
});

/// Tells a task that the bus was suspended: the computer sleeps, or the cable is
/// out. Without VBUS detection a board with its own power sees no more of that,
/// and its endpoints stay enabled.
///
/// Give a `&mut &Suspension` to [`Builder::handler`].
pub struct Suspension(Signal<CriticalSectionRawMutex, ()>);

impl Default for Suspension {
    fn default() -> Self {
        Self::new()
    }
}

impl Suspension {
    pub const fn new() -> Self {
        Self(Signal::new())
    }

    /// Waits for the next suspension, or returns at once if there was one since
    /// the last call. For one task.
    pub async fn wait(&self) {
        self.0.wait().await;
    }

    pub fn forget(&self) {
        self.0.reset();
    }
}

impl Handler for &Suspension {
    fn suspended(&mut self, suspended: bool) {
        if suspended {
            self.0.signal(());
        }
    }
}

/// Seed resources required by the internal full-speed USB peripheral.
pub struct UsbResources {
    pub(crate) peripheral: embassy_stm32::Peri<'static, peripherals::USB_OTG_FS>,
    pub(crate) dm: embassy_stm32::Peri<'static, peripherals::PA11>,
    pub(crate) dp: embassy_stm32::Peri<'static, peripherals::PA12>,
}

impl UsbResources {
    /// Construct the Embassy full-speed USB driver for the Seed's onboard USB
    /// connector.
    ///
    /// VBUS detection is disabled because the current development target is a
    /// bus-powered device. A self-powered product must revisit this setting for
    /// USB compliance.
    pub fn driver<'d>(
        self,
        endpoint_out_buffer: &'d mut [u8],
    ) -> Driver<'d, peripherals::USB_OTG_FS> {
        let mut config = usb::Config::default();
        config.vbus_detection = false;
        Driver::new_fs(
            self.peripheral,
            Irqs,
            self.dp,
            self.dm,
            endpoint_out_buffer,
            config,
        )
    }
}
