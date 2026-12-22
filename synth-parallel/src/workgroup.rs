//! macOS workgroups: threads that work towards one deadline.
//!
//! CoreAudio puts a device's IO thread in a workgroup. Threads that join it are
//! scheduled with the IO thread, on cores that run at its speed. A real-time
//! thread outside it may sit on a slow core, and then the conductor waits for
//! it longer than it would take to do the work alone.

#[cfg(target_os = "macos")]
pub(crate) use macos::Membership;
#[cfg(target_os = "macos")]
pub use macos::Workgroup;

#[cfg(not(target_os = "macos"))]
pub(crate) use elsewhere::Membership;
#[cfg(not(target_os = "macos"))]
pub use elsewhere::Workgroup;

#[cfg(target_os = "macos")]
mod macos {
    use std::{ffi::c_void, io, marker::PhantomData, ptr::NonNull};

    /// A counted reference to an `os_workgroup_t`.
    #[derive(Debug)]
    pub struct Workgroup(NonNull<c_void>);

    // SAFETY: a workgroup is a reference-counted system object made to be
    // handed to other threads, which join it.
    unsafe impl Send for Workgroup {}
    // SAFETY: as above; every operation on it is thread-safe.
    unsafe impl Sync for Workgroup {}

    impl Workgroup {
        /// Takes over one reference to the workgroup `raw`.
        ///
        /// # Safety
        ///
        /// `raw` must be a live `os_workgroup_t` whose reference the caller
        /// owns and gives up.
        pub unsafe fn from_retained(raw: NonNull<c_void>) -> Self {
            Self(raw)
        }

        /// Adds the calling thread, until the membership is dropped.
        pub(crate) fn join(&self) -> io::Result<Membership> {
            let mut token = JoinToken {
                signature: 0,
                opaque: [0; JOIN_TOKEN_BYTES],
            };
            // SAFETY: the workgroup is alive and `token` has the layout of the
            // system's join token.
            match unsafe { os_workgroup_join(self.0.as_ptr(), &mut token) } {
                0 => Ok(Membership {
                    workgroup: self.clone(),
                    token,
                    _same_thread: PhantomData,
                }),
                error => Err(io::Error::from_raw_os_error(error)),
            }
        }
    }

    impl Clone for Workgroup {
        fn clone(&self) -> Self {
            // SAFETY: the workgroup is alive.
            unsafe { os_retain(self.0.as_ptr()) };
            Self(self.0)
        }
    }

    impl Drop for Workgroup {
        fn drop(&mut self) {
            // SAFETY: this value owns one reference.
            unsafe { os_release(self.0.as_ptr()) };
        }
    }

    /// The calling thread's place in a workgroup. A thread must leave before it
    /// ends, so this stays on the thread that joined.
    pub(crate) struct Membership {
        workgroup: Workgroup,
        token: JoinToken,
        _same_thread: PhantomData<*const ()>,
    }

    impl Drop for Membership {
        fn drop(&mut self) {
            // SAFETY: this thread joined with this token (the value is not
            // `Send`), and has not left yet.
            unsafe { os_workgroup_leave(self.workgroup.0.as_ptr(), &mut self.token) };
        }
    }

    /// `__OS_WORKGROUP_JOIN_TOKEN_SIZE__` of `<os/workgroup_base.h>` on 64-bit
    /// systems, the only ones that have workgroups.
    const JOIN_TOKEN_BYTES: usize = 36;

    /// `os_workgroup_join_token_s`.
    #[repr(C)]
    struct JoinToken {
        signature: u32,
        opaque: [u8; JOIN_TOKEN_BYTES],
    }

    // libSystem, macOS 11 and later.
    unsafe extern "C" {
        fn os_workgroup_join(workgroup: *mut c_void, token: *mut JoinToken) -> i32;
        fn os_workgroup_leave(workgroup: *mut c_void, token: *mut JoinToken);
        fn os_retain(object: *mut c_void) -> *mut c_void;
        fn os_release(object: *mut c_void);
    }
}

#[cfg(not(target_os = "macos"))]
mod elsewhere {
    use std::io;

    /// Other systems have no workgroups, so there is no value of this type.
    #[derive(Clone, Debug)]
    pub enum Workgroup {}

    impl Workgroup {
        pub(crate) fn join(&self) -> io::Result<Membership> {
            match *self {}
        }
    }

    pub(crate) enum Membership {}
}
