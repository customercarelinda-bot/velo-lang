//! Peak resident memory from the OS, including interpreter and process startup.
use std::{io, process::Child};

#[cfg(windows)]
pub fn wait(child: &mut Child) -> io::Result<u64> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        remaining: [usize; 7],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(process: *mut c_void, info: *mut Counters, size: u32) -> i32;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other(status.to_string()));
    }
    let size = size_of::<Counters>() as u32;
    let mut counters = Counters {
        size,
        ..Default::default()
    };
    // The child process object and its lifetime high water mark are kept
    // alive by Child's owned HANDLE until it is dropped.
    if unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &mut counters, size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(counters.peak_working_set as u64)
}

#[cfg(unix)]
pub fn wait(child: &mut Child) -> io::Result<u64> {
    let mut status = 0;
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    loop {
        // Reap just this child. RUSAGE_CHILDREN would include earlier runs.
        let result = unsafe {
            libc::wait4(
                child.id() as libc::pid_t,
                &mut status,
                0,
                usage.as_mut_ptr(),
            )
        };
        if result != -1 {
            break;
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    if status != 0 {
        return Err(io::Error::other(format!("wait status {status}")));
    }
    let peak = unsafe { usage.assume_init() }.ru_maxrss as u64;
    Ok(if cfg!(target_os = "macos") {
        peak
    } else {
        peak * 1024
    })
}
