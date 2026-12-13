use windows::Win32::{
    Foundation::HWND, System::Threading::GetCurrentProcessId,
    UI::WindowsAndMessaging::GetWindowThreadProcessId,
};

pub(crate) fn owner(window: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: Win32 validates the handle and writes into the supplied PID.
    (unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) } != 0).then_some(pid)
}

pub(crate) fn current() -> u32 {
    // SAFETY: This query takes no arguments.
    unsafe { GetCurrentProcessId() }
}

pub(crate) fn is_own(window: HWND) -> bool {
    owner(window) == Some(current())
}
