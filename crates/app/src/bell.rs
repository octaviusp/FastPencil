//! Wakes a thread the moment an agent tells of its work, by the kernel's word that the file
//! grew. Nothing runs in between.

use std::ffi::{c_int, c_void};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

/// `struct kevent` of <sys/event.h>.
#[repr(C)]
struct Kevent {
    ident: usize,
    filter: i16,
    flags: u16,
    fflags: u32,
    data: isize,
    udata: *mut c_void,
}

#[repr(C)]
struct Timespec {
    seconds: i64,
    nanos: i64,
}

unsafe extern "C" {
    fn kqueue() -> c_int;
    fn kevent(queue: c_int, changes: *const Kevent, change_count: c_int, events: *mut Kevent, event_count: c_int, timeout: *const Timespec) -> c_int;
}

const EVFILT_VNODE: i16 = -4;
const EV_ADD: u16 = 0x1;
const EV_CLEAR: u16 = 0x20;
const NOTE_WRITE: u32 = 0x2;
const NOTE_EXTEND: u32 = 0x4;

/// The queue, and the file it listens to, which must stay open.
pub struct Bell(Option<(c_int, File)>);

impl Bell {
    pub fn new() -> Self {
        Self(fastpencil_core::live::folder().and_then(|folder| Self::on(&folder.join("live"))))
    }

    fn on(path: &std::path::Path) -> Option<(c_int, File)> {
        std::fs::create_dir_all(path.parent()?).ok()?;
        // Made here if no agent has yet: there is nothing else to listen to.
        let file = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path).ok()?;
        let wanted = Kevent { ident: file.as_raw_fd() as usize, filter: EVFILT_VNODE, flags: EV_ADD | EV_CLEAR, fflags: NOTE_WRITE | NOTE_EXTEND, data: 0, udata: std::ptr::null_mut() };
        // SAFETY: plain system calls; `wanted` is one whole event and no answer is asked for.
        let (queue, added) = unsafe {
            let queue = kqueue();
            (queue, kevent(queue, &raw const wanted, 1, std::ptr::null_mut(), 0, std::ptr::null()))
        };
        (queue >= 0 && added == 0).then_some((queue, file))
    }

    /// Waits for news, no longer than `most`; whether there is any.
    pub fn wait(&self, most: Duration) -> bool {
        let Some((queue, _)) = &self.0 else {
            std::thread::sleep(most);
            return false;
        };
        let timeout = Timespec { seconds: most.as_secs() as i64, nanos: most.subsec_nanos().into() };
        let mut event = Kevent { ident: 0, filter: 0, flags: 0, fflags: 0, data: 0, udata: std::ptr::null_mut() };
        // SAFETY: there is room for the one event asked for.
        let count = unsafe { kevent(*queue, std::ptr::null(), 0, &raw mut event, 1, &raw const timeout) };
        if count < 0 {
            // It would come back at once, again and again.
            std::thread::sleep(most);
        }
        count > 0
    }
}
