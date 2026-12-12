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
        let (mut dpi_x, mut dpi_y) = (0, 0);
        let result =
            unsafe { GetDpiForMonitor(self.monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
        let dpi = if result.is_ok() && dpi_x != 0 {
            dpi_x
        } else {
            96
        };
        let [x, y, w, h] = logical_bar_bounds(self.rect, dpi);
        WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
    }
}

pub(super) fn nonactivating_window(window: &mut gpui::Window, monitor: u64) -> Option<HWND> {
    let title = format!("loomwm bar / {} / {monitor}", unsafe {
        GetCurrentThreadId()
    });
    // GPUI does not re-export its raw handle trait. Name this window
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
