use loom_core::{MonitorSnapshot, Rect};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect},
        System::Threading::GetCurrentThreadId,
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                SetThreadDpiAwarenessContext,
            },
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                FindWindowW, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId,
                MA_NOACTIVATE, PA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
                SetWindowLongPtrW, SetWindowPos, WM_MOUSEACTIVATE, WM_POINTERACTIVATE,
                WS_EX_NOACTIVATE,
            },
        },
    },
    core::{HSTRING, PCWSTR},
};

pub(super) struct PerMonitorDpi(DPI_AWARENESS_CONTEXT);

impl PerMonitorDpi {
    pub(super) fn enter() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for PerMonitorDpi {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

pub(super) fn bar_rect(monitor: &MonitorSnapshot, height: i32) -> Rect {
    let area = monitor.work_area;
    let bounds = monitor.bounds;
    let bounds = RECT {
        left: bounds.x,
        top: bounds.y,
        right: bounds.x + bounds.w,
        bottom: bounds.y + bounds.h,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let native = unsafe {
        let handle = MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL);
        !handle.is_invalid() && GetMonitorInfoW(handle, &mut info).as_bool()
    };
    let shell = info.rcWork;
    // The core snapshot includes the space already reserved for the bar. Recover
    // the unreserved top from the shell without covering an existing taskbar.
    let top = if native
        && info.rcMonitor == bounds
        && shell.left == area.x
        && shell.right == area.x + area.w
        && shell.bottom == area.y + area.h
        && shell.top <= area.y
    {
        shell.top
    } else {
        area.y
    };
    Rect {
        x: area.x,
        y: top,
        w: area.w,
        h: height.max(1),
    }
}

pub(super) fn nonactivating_window(window: &mut gpui::Window, monitor: u64) -> Option<HWND> {
    let title = format!("loomwm bar / {} / {monitor}", unsafe {
        GetCurrentThreadId()
    });
    // GPUI does not re-export its raw handle trait. Name this hidden window
    // before looking it up, and verify it belongs to our GUI thread.
    window.set_window_title(&title);
    unsafe {
        let hwnd = FindWindowW(PCWSTR::null(), &HSTRING::from(title)).ok()?;
        if GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() {
            return None;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize) == 0
            || !SetWindowSubclass(hwnd, Some(no_activate), 1, 0).as_bool()
        {
            return None;
        }
        Some(hwnd)
    }
}

unsafe extern "system" fn no_activate(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        // GPUI's Windows backend explicitly returns MA_ACTIVATE. Override it
        // without swallowing the click or preventing GPUI from delivering input.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_POINTERACTIVATE => LRESULT(PA_NOACTIVATE as isize),
        _ => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
    }
}

pub(super) fn place(hwnd: HWND, rect: Rect) -> windows::core::Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
        )
    }
}
