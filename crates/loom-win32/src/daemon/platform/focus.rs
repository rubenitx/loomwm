use std::sync::{Mutex, PoisonError};

use loom_core::WindowId;
use windows::Win32::{
    Foundation::HWND,
    System::{
        SystemInformation::GetTickCount,
        Threading::{AttachThreadInput, GetCurrentThreadId},
    },
    UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    },
};

use super::{app_name, windows as managed_windows};
use crate::{daemon::decisions::ForegroundGuard, window_process};

static FOREGROUND: Mutex<ForegroundGuard> = Mutex::new(ForegroundGuard::new());

pub(super) fn record(id: WindowId, tick: u32, managed: bool) {
    FOREGROUND
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .record(id, tick, managed);
}

pub(in crate::daemon) fn tick() -> u32 {
    // SAFETY: this reads the same millisecond clock as WinEvent timestamps.
    unsafe { GetTickCount() }
}

pub(super) fn blocked(window: HWND, reason: &str, scheduled: Option<u32>) -> bool {
    let current = foreground();
    let id = managed_windows::id(current);
    let now = tick();
    let managed = managed_windows::tracked(id);
    let blocked = {
        let mut guard = FOREGROUND.lock().unwrap_or_else(PoisonError::into_inner);
        guard.observe(id, now, managed);
        if current == window {
            None
        } else {
            guard.blocked(now, scheduled)
        }
    };
    if let Some(cause) = blocked {
        log::debug!(
            "activate skipped: reason={reason}, target={}, foreground_exe={:?}, cause={cause}",
            managed_windows::id(window).0,
            foreground_exe(current),
        );
    }
    blocked.is_some()
}

fn foreground_exe(window: HWND) -> String {
    window_process::owner(window)
        .map(managed_windows::process_path)
        .map_or_else(String::new, |path| app_name(&path))
}

pub(super) fn foreground() -> HWND {
    // SAFETY: no inputs are required to query the foreground window.
    unsafe { GetForegroundWindow() }
}

pub(crate) fn activate(window: HWND, reason: &str, scheduled: Option<u32>) -> bool {
    log::debug!(
        "activate: reason={reason}, target={}, foreground_exe={:?}",
        managed_windows::id(window).0,
        foreground_exe(foreground()),
    );
    if blocked(window, reason, scheduled) {
        return false;
    }
    if foreground() == window {
        return true;
    }
    // SAFETY: these UI APIs validate window handles; Windows grants activation when permitted.
    unsafe {
        if SetForegroundWindow(window).as_bool() {
            return true;
        }
        if blocked(window, reason, scheduled) {
            return false;
        }
        let current = GetCurrentThreadId();
        let foreground_thread = GetWindowThreadProcessId(foreground(), None);
        if foreground_thread == 0
            || current == foreground_thread
            || !AttachThreadInput(current, foreground_thread, true).as_bool()
        {
            return false;
        }
        let _attachment = InputAttachment(current, foreground_thread);
        if blocked(window, reason, scheduled) {
            return false;
        }
        let _ = BringWindowToTop(window);
        let activated = SetForegroundWindow(window).as_bool();
        if !activated {
            log::debug!(
                "Windows denied activating HWND {}",
                managed_windows::id(window).0
            );
        }
        activated
    }
}

struct InputAttachment(u32, u32);

impl Drop for InputAttachment {
    fn drop(&mut self) {
        // SAFETY: these queues were attached by this thread.
        let _ = unsafe { AttachThreadInput(self.0, self.1, false) };
    }
}
