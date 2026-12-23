//! Asking the system to run a thread that reads a fast link ahead of ordinary work.
//!
//! A driver calls this on the thread that resubmits its reads: while that thread waits for a
//! processor, the reads that wait run out and the device cannot send.

/// Raises the scheduling priority of the calling thread, for as long as it lives. On macOS it
/// gets the quality of service "user interactive", on Windows the priority "highest". Where that
/// does not work, or is not done, the thread stays as it was and the error says why.
///
/// Linux needs a privilege for a higher priority (`CAP_SYS_NICE` or rtkit), so nothing is done
/// there. Threads of a transport's own (nusb's events thread) are not changed.
pub fn raise_reading_priority() -> Result<(), String> {
    raise()
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // one call into the system, which has no safe wrapper in our dependencies
fn raise() -> Result<(), String> {
    // SAFETY: takes two values, touches no memory of ours and changes the calling thread only.
    let status =
        unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
    match status {
        0 => Ok(()),
        code => Err(format!(
            "macOS refused the higher quality of service: {}.",
            std::io::Error::from_raw_os_error(code)
        )),
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // two calls into the system, which have no safe wrapper in our dependencies
fn raise() -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: `GetCurrentThread` gives a pseudo handle for the calling thread that needs no
    // closing, and `SetThreadPriority` touches no memory of ours.
    let done = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    if done != 0 {
        Ok(())
    } else {
        Err(format!("Windows refused the higher priority: {}.", std::io::Error::last_os_error()))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn raise() -> Result<(), String> {
    Err("A higher priority is not asked for on this system: it would need a privilege.".to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thread_is_raised_where_it_can_be_and_told_why_where_not() {
        // on a thread of its own, so that the test runner's stay as they are
        let raised = std::thread::spawn(super::raise_reading_priority).join().unwrap();
        if cfg!(any(target_os = "macos", windows)) {
            assert_eq!(raised, Ok(()));
        } else {
            assert!(raised.unwrap_err().contains("privilege"));
        }
    }
}
