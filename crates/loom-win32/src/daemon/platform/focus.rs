use windows::Win32::{
    Foundation::HWND,
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
    UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    },
};

pub(super) fn foreground() -> HWND {
    // SAFETY: no inputs are required to query the foreground window.
    unsafe { GetForegroundWindow() }
}

pub(super) fn activate(window: HWND) -> bool {
    // SAFETY: these UI APIs validate window handles; Windows grants activation when permitted.
    unsafe {
        if SetForegroundWindow(window).as_bool() {
            return true;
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
        let _ = BringWindowToTop(window);
        SetForegroundWindow(window).as_bool()
    }
}

struct InputAttachment(u32, u32);

impl Drop for InputAttachment {
    fn drop(&mut self) {
        // SAFETY: these queues were attached by this thread.
        let _ = unsafe { AttachThreadInput(self.0, self.1, false) };
    }
}
