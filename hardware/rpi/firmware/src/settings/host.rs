//! What a host over MIDI changes and asks about, between the MIDI thread and
//! the settings, which the screen thread has.

use std::sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU8, AtomicU32, Ordering},
};

use noctum_protocol::link::device::Setting;

/// What the unit is called until it is named.
pub const DEFAULT_NAME: &str = "Noctum Mini";

static DEVICE: AtomicU8 = AtomicU8::new(0);
static NAME: Mutex<String> = Mutex::new(String::new());
static ASKED: Mutex<Vec<Setting>> = Mutex::new(Vec::new());
static OVERRUNS: AtomicU32 = AtomicU32::new(0);
static ERROR: Mutex<String> = Mutex::new(String::new());

pub fn device() -> u8 {
    DEVICE.load(Ordering::Relaxed)
}

pub fn select_device(device: u8) {
    DEVICE.store(device, Ordering::Relaxed);
}

pub fn name() -> String {
    let name = lock(&NAME);
    if name.is_empty() {
        DEFAULT_NAME.into()
    } else {
        name.clone()
    }
}

pub fn select_name(name: &str) {
    *lock(&NAME) = name.into();
}

/// Leaves a change for the settings to make.
pub fn ask(setting: Setting) {
    lock(&ASKED).push(setting);
}

pub fn take_asked() -> Vec<Setting> {
    std::mem::take(&mut *lock(&ASKED))
}

pub fn count_overrun() {
    OVERRUNS.fetch_add(1, Ordering::Relaxed);
}

pub fn overruns() -> u32 {
    OVERRUNS.load(Ordering::Relaxed)
}

/// Says that something failed, in the log and to a host that asks.
pub fn report(error: String) {
    eprintln!("noctum: {error}");
    *lock(&ERROR) = error;
}

pub fn last_error() -> String {
    lock(&ERROR).clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
