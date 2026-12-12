use gpui::{Bounds, DisplayId, WindowBounds, point, px, size};
use loom_core::{MonitorSnapshot, Rect};

use crate::presentation::logical_bar_bounds;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
        System::Threading::GetCurrentThreadId,
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
            },
            Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW},
            WindowsAndMessaging::{
                FindWindowW, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW,
                GetWindowThreadProcessId, MA_NOACTIVATE, PA_NOACTIVATE, SW_SHOWNORMAL,
                SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos,
                WM_MOUSEACTIVATE, WM_POINTERACTIVATE, WS_EX_NOACTIVATE,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

pub(super) fn foreground() -> HWND {
    // SAFETY: This only reads the current foreground HWND and does not dereference it.
    unsafe { GetForegroundWindow() }
}

pub(super) struct PerMonitorDpi(DPI_AWARENESS_CONTEXT);

impl PerMonitorDpi {
    pub(super) fn enter() -> Self {
        // SAFETY: This modifies only the current thread and uses a predefined DPI context.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for PerMonitorDpi {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: The saved context was returned for the current UI thread.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

pub(super) struct BarPlacement {
    pub rect: Rect,
    pub display: DisplayId,
    monitor: HMONITOR,
}

impl BarPlacement {
    pub(super) fn new(monitor: &MonitorSnapshot, height: i32) -> Self {
        // Both the daemon and GPUI Windows use the HMONITOR as their display ID.
        let handle = HMONITOR(monitor.id.0 as usize as _);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // The snapshot area has already reserved space for the bar; the native
        // area excludes only shell appbars (e.g. the taskbar).
        // SAFETY: info has the required size and remains writable during the call.
        let area = if unsafe { GetMonitorInfoW(handle, &mut info).as_bool() } {
            let shell = info.rcWork;
            Rect::new(
                shell.left,
                shell.top,
                shell.right - shell.left,
                shell.bottom - shell.top,
            )
        } else {
            monitor.work_area
        };
        Self {
            rect: Rect::new(area.x, area.y, area.w, height.max(1)),
            display: DisplayId::new(monitor.id.0),
            monitor: handle,
        }
    }

    pub(super) fn window_bounds(&self) -> WindowBounds {
        logical_window_bounds(self.monitor, self.rect)
    }
}

pub(super) fn overlay_bounds(monitor: &MonitorSnapshot) -> WindowBounds {
    logical_window_bounds(HMONITOR(monitor.id.0 as usize as _), monitor.bounds)
}

pub(super) fn logical_window_bounds(monitor: HMONITOR, rect: Rect) -> WindowBounds {
    let [x, y, w, h] = logical_bar_bounds(rect, monitor_dpi(monitor));
    WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
}

pub(super) fn monitor_dpi(monitor: HMONITOR) -> u32 {
    let (mut dpi_x, mut dpi_y) = (0, 0);
    // SAFETY: The monitor comes from the current snapshot; both DPI outputs are writable.
    let result = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if result.is_ok() && dpi_x != 0 {
        dpi_x
    } else {
        96
    }
}

pub(super) fn window_handle(window: &mut gpui::Window, kind: &str, monitor: u64) -> Option<HWND> {
    // SAFETY: GetCurrentThreadId takes no arguments and returns the calling thread's ID.
    let thread = unsafe { GetCurrentThreadId() };
    let title = format!("loomwm {kind} / {thread} / {monitor}");
    // GPUI does not re-export its raw handle trait. Name this window
    // before looking it up, and verify it belongs to our GUI thread.
    window.set_window_title(&title);
    // SAFETY: The title is a live NUL-terminated string; no output pointer is needed.
    unsafe {
        let hwnd = FindWindowW(PCWSTR::null(), &HSTRING::from(title)).ok()?;
        (GetWindowThreadProcessId(hwnd, None) == thread).then_some(hwnd)
    }
}

pub(super) fn nonactivating_window(window: &mut gpui::Window, monitor: u64) -> Option<HWND> {
    let hwnd = window_handle(window, "bar", monitor)?;
    // SAFETY: The handle belongs to this GUI thread and the subclass uses no custom data.
    unsafe {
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
        // SAFETY: Forward the original message arguments within the active subclass callback.
        _ => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
    }
}

/// Opens `path` with its default application (the user's editor for `config.toml`).
pub(super) fn open_file(path: &std::path::Path) -> Result<(), String> {
    let target = HSTRING::from(path.to_string_lossy().as_ref());
    // SAFETY: both strings are live NUL-terminated UTF-16 buffers for the duration of the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &target,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success with a value greater than 32.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open {}", path.display()))
    }
}

pub(super) fn place(hwnd: HWND, rect: Rect) -> windows::core::Result<()> {
    // SAFETY: HWND is an opaque handle validated by Win32; no pointer buffers are passed.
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
