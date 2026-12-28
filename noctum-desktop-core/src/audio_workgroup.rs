//! The macOS workgroup of an output device's IO thread, which `cpal` does not
//! give access to.

use noctum_parallel::Workgroup;

/// The workgroup the callbacks of `device` run in; `None` when CoreAudio does
/// not say, and on other systems.
#[cfg(target_os = "macos")]
pub(crate) fn of_output(device: &cpal::Device) -> Option<Workgroup> {
    use std::{ffi::c_void, ptr::NonNull};

    use cpal::traits::DeviceTrait;
    use objc2_core_audio::{
        AudioDeviceID, kAudioDevicePropertyIOThreadOSWorkgroup,
        kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectSystemObject,
    };
    use objc2_core_foundation::CFString;

    let id = device.id().ok()?;
    let uid = CFString::from_str(id.id());
    let uid: *const CFString = &*uid;
    // SAFETY: the property takes a CFString and gives an AudioDeviceID.
    let device: AudioDeviceID = unsafe {
        property(
            kAudioObjectSystemObject as u32,
            kAudioHardwarePropertyTranslateUIDToDevice,
            Some(&uid),
        )
    }?;
    // SAFETY: the property gives an `os_workgroup_t`, null or retained.
    let workgroup: *mut c_void = unsafe {
        property(
            device,
            kAudioDevicePropertyIOThreadOSWorkgroup,
            None::<&u32>,
        )
    }?;
    // SAFETY: CoreAudio leaves the release of the workgroup to the caller.
    NonNull::new(workgroup).map(|raw| unsafe { Workgroup::from_retained(raw) })
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn of_output(_device: &cpal::Device) -> Option<Workgroup> {
    None
}

/// Reads the global property `selector` of `object`.
///
/// # Safety
///
/// The property's value must be a `T`, and its qualifier, if it takes one, a
/// `Q`.
#[cfg(target_os = "macos")]
unsafe fn property<T, Q>(object: u32, selector: u32, qualifier: Option<&Q>) -> Option<T> {
    use std::{
        mem::{MaybeUninit, size_of},
        ptr::{self, NonNull},
    };

    use objc2_core_audio::{
        AudioObjectGetPropertyData, AudioObjectPropertyAddress, kAudioObjectPropertyElementMain,
        kAudioObjectPropertyScopeGlobal,
    };

    let address = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    let mut size = size_of::<T>() as u32;
    let mut value = MaybeUninit::<T>::uninit();
    // SAFETY: every pointer is live for the call and sized as stated; the
    // caller vouches for the types.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            qualifier.map_or(0, |_| size_of::<Q>() as u32),
            qualifier.map_or(ptr::null(), |qualifier| ptr::from_ref(qualifier).cast()),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    // SAFETY: CoreAudio reports that it wrote a whole `T`.
    (status == 0 && size as usize == size_of::<T>()).then(|| unsafe { value.assume_init() })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use cpal::traits::HostTrait;

    use noctum_parallel::{PoolConfig, Setup, WorkerPool};

    use crate::audio_workgroup::of_output;

    /// Starts no audio. Does nothing on a machine without an output device.
    #[test]
    fn workers_join_and_leave_the_workgroup_of_the_default_output() {
        let Some(device) = cpal::default_host().default_output_device() else {
            return;
        };
        let Some(workgroup) = of_output(&device) else {
            return;
        };
        for _ in 0..3 {
            let pool = WorkerPool::new(&PoolConfig {
                workgroup: Some(workgroup.clone()),
                ..PoolConfig::with_threads(3)
            })
            .unwrap();
            for report in pool.reports() {
                assert!(matches!(report.workgroup, Setup::Applied(())), "{report:?}");
            }
        }
    }
}
