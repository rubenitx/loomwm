use std::{os::windows::io::AsRawHandle, thread::JoinHandle, time::Instant};

use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    System::Threading::WaitForSingleObject,
};

pub(super) fn wait_for_thread<T>(
    thread: &JoinHandle<T>,
    timeout: std::time::Duration,
) -> windows::Win32::Foundation::WAIT_EVENT {
    let timeout = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
    // SAFETY: the join handle owns a live thread handle for the duration of this wait.
    unsafe { WaitForSingleObject(HANDLE(thread.as_raw_handle()), timeout) }
}

pub(super) fn join_until(thread: JoinHandle<()>, deadline: Instant, name: &str) {
    let result = wait_for_thread(&thread, deadline.saturating_duration_since(Instant::now()));
    if result == WAIT_OBJECT_0 {
        if thread.join().is_err() {
            log::warn!("{name} thread panicked");
        }
    } else {
        log::warn!("{name} thread did not finish in time (wait result {result:?})");
    }
}
