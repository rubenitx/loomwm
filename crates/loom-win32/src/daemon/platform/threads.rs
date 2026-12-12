use std::{os::windows::io::AsRawHandle, thread::JoinHandle, time::Instant};

use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    System::Threading::WaitForSingleObject,
};

pub(super) fn join_until(thread: JoinHandle<()>, deadline: Instant, name: &str) {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let timeout = remaining.as_millis().min(u128::from(u32::MAX - 1)) as u32;
    // SAFETY: the join handle owns a live thread handle for the duration of this wait.
    let result = unsafe { WaitForSingleObject(HANDLE(thread.as_raw_handle()), timeout) };
    if result == WAIT_OBJECT_0 {
        if thread.join().is_err() {
            log::warn!("{name} thread panicked");
        }
    } else {
        log::warn!("{name} thread did not finish in time (wait result {result:?})");
    }
}
