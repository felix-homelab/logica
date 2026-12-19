//! What the engine's capture guard asks of the machine (issue #186, ADR 0018): the space left on
//! the disk that holds a folder, and how much memory the machine has. `logica-core` does no I/O,
//! so the engine asks here and passes the numbers in.
//!
//! These are our own calls of each system's documented functions, one per operating system, so no
//! dependency is added: `statfs` on macOS, `statvfs` on 64-bit Linux, `GetDiskFreeSpaceExW` on
//! Windows for the disk; `sysctlbyname("hw.memsize")` on macOS, `/proc/meminfo` on Linux and
//! `GlobalMemoryStatusEx` on Windows for the memory. Elsewhere both answer `Unsupported`.

use std::io;
use std::path::Path;

/// Bytes the current user can still write on the disk that holds `path` (an existing file or
/// folder).
pub fn free_space(path: &Path) -> io::Result<u64> {
    imp::free_space(path)
}

/// Bytes of physical memory in the machine.
pub fn total_memory() -> io::Result<u64> {
    imp::total_memory()
}

#[cfg(unix)]
fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the path has a NUL byte in it"))
}

/// Reads a native-endian integer of `N` bytes at byte `at` of a buffer the system filled.
#[cfg(any(target_os = "macos", all(target_os = "linux", target_pointer_width = "64")))]
fn field<const N: usize>(buf: &[u64], at: usize) -> u64 {
    let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_ne_bytes()).skip(at).take(N).collect();
    let mut b = [0u8; 8];
    if cfg!(target_endian = "little") {
        b[..N].copy_from_slice(&bytes);
        u64::from_le_bytes(b)
    } else {
        b[8 - N..].copy_from_slice(&bytes);
        u64::from_be_bytes(b)
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod imp {
    use super::{c_path, field};
    use std::ffi::{c_char, c_int, c_void};
    use std::io;
    use std::path::Path;

    unsafe extern "C" {
        // `struct statfs` with 64-bit inode numbers: `f_bsize` (u32) at byte 0, `f_bavail` (u64)
        // at byte 24, 2,168 bytes in all (<sys/mount.h>). On Intel Macs that layout is the
        // `$INODE64` variant of the call.
        #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
        fn statfs(path: *const c_char, buf: *mut c_void) -> c_int;
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_len: *mut usize,
            new: *mut c_void,
            new_len: usize,
        ) -> c_int;
    }

    pub fn free_space(path: &Path) -> io::Result<u64> {
        let path = c_path(path)?;
        // larger than the structure, so a layout that grew cannot write past it
        let mut buf = [0u64; 512];
        // SAFETY: `path` is NUL-terminated and `buf` is writable and larger than `struct statfs`.
        let r = unsafe { statfs(path.as_ptr(), buf.as_mut_ptr().cast()) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(field::<4>(&buf, 0).saturating_mul(field::<8>(&buf, 24)))
    }

    pub fn total_memory() -> io::Result<u64> {
        let mut bytes = 0u64;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: the name is NUL-terminated; `bytes` is writable for `len` bytes.
        let r = unsafe {
            sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut bytes).cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(bytes)
    }
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
#[allow(unsafe_code)]
mod imp {
    use super::{c_path, field};
    use std::ffi::{c_char, c_int, c_void};
    use std::io;
    use std::path::Path;

    unsafe extern "C" {
        // `struct statvfs` on 64-bit Linux (glibc and musl): `f_frsize` at byte 8 and `f_bavail`
        // at byte 32, both 64 bits, 112 bytes in all (<sys/statvfs.h>).
        fn statvfs(path: *const c_char, buf: *mut c_void) -> c_int;
    }

    pub fn free_space(path: &Path) -> io::Result<u64> {
        let path = c_path(path)?;
        let mut buf = [0u64; 512];
        // SAFETY: `path` is NUL-terminated and `buf` is writable and larger than `struct statvfs`.
        let r = unsafe { statvfs(path.as_ptr(), buf.as_mut_ptr().cast()) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(field::<8>(&buf, 8).saturating_mul(field::<8>(&buf, 32)))
    }

    pub fn total_memory() -> io::Result<u64> {
        let info = std::fs::read_to_string("/proc/meminfo")?;
        info.lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))
            .and_then(|v| v.trim().strip_suffix("kB"))
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|kb| kb.saturating_mul(1024))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "/proc/meminfo has no MemTotal"))
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    /// `MEMORYSTATUSEX` (<sysinfoapi.h>).
    #[repr(C)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            free: *mut c_void,
        ) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    }

    pub fn free_space(path: &Path) -> io::Result<u64> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let (mut free, mut total) = (0u64, 0u64);
        // SAFETY: `wide` is NUL-terminated; both outputs are writable u64s; the last may be null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(wide.as_ptr(), &raw mut free, &raw mut total, std::ptr::null_mut())
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(free) }
    }

    pub fn total_memory() -> io::Result<u64> {
        let mut s = MemoryStatus {
            length: u32::try_from(std::mem::size_of::<MemoryStatus>()).unwrap_or(64),
            load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        // SAFETY: `s` is a writable MEMORYSTATUSEX with its length set, as the call requires.
        let ok = unsafe { GlobalMemoryStatusEx(&raw mut s) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(s.total_phys) }
    }
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_pointer_width = "64"), windows)))]
mod imp {
    use std::io;
    use std::path::Path;

    fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "this system's free space and memory are not read yet")
    }

    pub fn free_space(_: &Path) -> io::Result<u64> {
        Err(unsupported())
    }

    pub fn total_memory() -> io::Result<u64> {
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_of_a_real_folder_and_a_missing_one() {
        let dir = std::env::temp_dir();
        let free = free_space(&dir).unwrap();
        assert!(free > 0, "the temporary folder's disk has room");
        assert!(free < 1 << 60, "{free} bytes is not a real disk");
        assert!(free_space(&dir.join("logica-no-such-folder-186")).is_err());
    }

    #[test]
    fn the_machine_has_memory() {
        let m = total_memory().unwrap();
        assert!((256 << 20..1 << 50).contains(&m), "{m} bytes of memory");
    }
}
