//! Asking the system to run a thread before others (#255).
//!
//! On macOS every thread a program starts has the default quality of service, that of nusb's
//! events and of a capture's stages too; only a program's first thread begins as
//! "user interactive", the highest class. A thread can only change its own class, so the one
//! that is to be urgent calls [`raise`] itself. This is our own call of a documented function
//! (`pthread_set_qos_class_self_np`), so no dependency is added for it, as in
//! `logica-formats`' `system.rs`.
//!
//! Elsewhere [`raise`] says that it cannot. Windows would need `SetThreadPriority` with
//! `THREAD_PRIORITY_HIGHEST`, or the multimedia class scheduler
//! (`AvSetMmThreadCharacteristicsW`), and no rights for either. Linux gives a real-time or a
//! better `nice` priority only to a program with `CAP_SYS_NICE` or a raised `RLIMIT_RTPRIO`,
//! or through the desktop's `rtkit` over D-Bus.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Wake;
use std::thread::Thread;

use crate::DeviceError;

/// The thread that called [`raise`] is urgent until this is dropped, which only it can do.
#[must_use = "the thread is urgent only as long as this is kept"]
#[derive(Debug)]
pub struct Raised {
    before: u32,
    /// A thread changes only its own class, so this must not go to another.
    own_thread: PhantomData<*const ()>,
}

impl Raised {
    /// Leaves the thread urgent until it ends.
    pub fn for_good(self) {
        std::mem::forget(self);
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        // the class was in use before, and one that is refused leaves the thread urgent
        let _ = imp::set(self.before);
    }
}

/// Makes the calling thread urgent.
pub fn raise() -> Result<Raised, DeviceError> {
    let before = imp::class();
    imp::set(imp::URGENT)
        .map_err(|why| DeviceError::new(format!("The thread could not be made urgent: {why}")))?;
    Ok(Raised { before, own_thread: PhantomData })
}

/// Wakes a thread that waits for a transfer, and makes the thread that says so urgent: that is
/// the one thread of nusb's events, which nothing else reaches.
pub(crate) struct UrgentEvents {
    pub(crate) reader: Thread,
    raised: AtomicBool,
}

impl UrgentEvents {
    /// For the thread that calls this to be woken.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self { reader: std::thread::current(), raised: AtomicBool::new(false) })
    }
}

impl Wake for UrgentEvents {
    fn wake(self: Arc<Self>) {
        self.reader.unpark();
        if !self.raised.swap(true, Ordering::Relaxed)
            && let Ok(raised) = raise()
        {
            raised.for_good();
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod imp {
    use std::ffi::{c_int, c_uint};

    // <sys/qos.h>, <pthread/qos.h>
    pub const URGENT: u32 = 0x21;
    const DEFAULT: u32 = 0x15;

    unsafe extern "C" {
        safe fn qos_class_self() -> c_uint;
        safe fn pthread_set_qos_class_self_np(class: c_uint, relative_priority: c_int) -> c_int;
    }

    pub fn class() -> u32 {
        // 0 is "unspecified", which cannot be set again
        match qos_class_self() {
            0 => DEFAULT,
            class => class,
        }
    }

    pub fn set(class: u32) -> Result<(), String> {
        match pthread_set_qos_class_self_np(class, 0) {
            0 => Ok(()),
            error => Err(std::io::Error::from_raw_os_error(error).to_string()),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub const URGENT: u32 = 0;

    pub fn class() -> u32 {
        0
    }

    pub fn set(_: u32) -> Result<(), String> {
        Err("Logica only does this on macOS.".to_string())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_thread_is_urgent_while_it_asks_and_as_before_afterwards() {
        // a thread of its own: a test's may have been changed by another
        std::thread::spawn(|| {
            let before = imp::class();
            assert_ne!(before, imp::URGENT, "a new thread is not urgent by itself");
            let raised = raise().unwrap();
            assert_eq!(imp::class(), imp::URGENT);
            drop(raised);
            assert_eq!(imp::class(), before);
            raise().unwrap().for_good();
            assert_eq!(imp::class(), imp::URGENT);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_thread_that_wakes_the_reader_becomes_urgent() {
        let events = UrgentEvents::new();
        let of_the_waking_thread = std::thread::spawn(move || {
            std::task::Waker::from(events).wake_by_ref();
            imp::class()
        });
        std::thread::park_timeout(std::time::Duration::from_secs(10));
        assert_eq!(of_the_waking_thread.join().unwrap(), imp::URGENT);
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    #[test]
    fn elsewhere_it_says_that_it_cannot() {
        assert!(super::raise().unwrap_err().0.contains("only does this on macOS"));
    }
}
