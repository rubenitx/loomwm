use std::cell::Cell;

use gpui::{AsyncApp, Bounds, Render, WindowBounds, WindowHandle, point, px, size};
use loom_core::{MonitorSnapshot, Rect, WindowId};

use crate::presentation::logical_bar_bounds;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
                DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
            },
            Gdi::{CreateRoundRectRgn, DeleteObject, HMONITOR, SetWindowRgn},
        },
        System::{
            StationsAndDesktops::{
                CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS,
                GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
            },
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
            },
            Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW},
            WindowsAndMessaging::{
                FindWindowW, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
                GetWindowThreadProcessId, MA_NOACTIVATE, PA_NOACTIVATE, SW_SHOWNORMAL,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, WM_DPICHANGED,
                WM_DWMCOMPOSITIONCHANGED, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_POINTERACTIVATE,
                WM_SIZE, WM_THEMECHANGED, WS_EX_NOACTIVATE,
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

const ROUNDED: usize = 1;
const FULL_CLIENT: usize = 2;

pub(super) fn glass_frame(hwnd: HWND, rounded: bool) {
    install_frame(hwnd, if rounded { ROUNDED } else { 0 });
}

fn install_frame(hwnd: HWND, flags: usize) {
    suppress_native_frame(hwnd);
    // SAFETY: This runs on the owning UI thread, outside any GPUI update borrow.
    unsafe {
        if SetWindowSubclass(hwnd, Some(glass_events), 2, flags).as_bool()
            && flags & FULL_CLIENT != 0
        {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    }
    if flags & ROUNDED != 0 {
        round_region(hwnd);
    }
}

fn suppress_native_frame(hwnd: HWND) {
    let border = DWMWA_COLOR_NONE;
    let corners = DWMWCP_DONOTROUND;
    let policy = DWMNCRP_DISABLED;
    // SAFETY: Each DWM attribute reads one matching value from a live pointer.
    // Older versions of Windows can reject these attributes.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border).cast(),
            size_of_val(&border) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            size_of_val(&corners) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&raw const policy).cast(),
            size_of_val(&policy) as u32,
        );
    }
}

thread_local! {
    static CLIPPING: Cell<bool> = const { Cell::new(false) };
}

fn round_region(hwnd: HWND) {
    // SetWindowRgn can dispatch geometry messages synchronously.
    if CLIPPING.replace(true) {
        return;
    }
    update_region(hwnd);
    CLIPPING.set(false);
}

fn update_region(hwnd: HWND) {
    // SAFETY: The HWND belongs to the calling thread. On success Win32 owns the region.
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if width <= 0 || height <= 0 {
            return;
        }
        let diameter = (28.0 * GetDpiForWindow(hwnd).max(96) as f32 / 96.0).round() as i32;
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
        if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

unsafe extern "system" fn glass_events(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    flags: usize,
) -> LRESULT {
    // GPUI's transparent title bar reclaims only the top inset. These non-resizable
    // panels draw their entire frame; leave the proposed client rect unchanged.
    if message == WM_NCCALCSIZE && flags & FULL_CLIENT != 0 {
        return LRESULT(0);
    }
    // SAFETY: Preserve GPUI's handling, then reapply only on changes to composition/geometry.
    let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
    match message {
        WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED => suppress_native_frame(hwnd),
        WM_SIZE | WM_DPICHANGED if flags & ROUNDED != 0 => round_region(hwnd),
        _ => {}
    }
    result
}

pub(super) type ActivateWindow = Option<fn(WindowId) -> bool>;

pub(super) fn raise<T: Render + 'static>(
    handle: WindowHandle<T>,
    cx: &mut AsyncApp,
    title: &str,
    activate: ActivateWindow,
    new: bool,
) {
    let hwnd = handle
        .update(cx, |_, window, _| window_handle(window, title, 0))
        .ok()
        .flatten();
    // Native activation can dispatch GPUI window messages synchronously.
    if let Some(hwnd) = hwnd {
        if new {
            install_frame(hwnd, ROUNDED | FULL_CLIENT);
        }
        if activate.is_some_and(|activate| activate(WindowId(hwnd.0 as usize as u64))) {
            return;
        }
    }
    let _ = handle.update(cx, |_, window, _| window.activate_window());
}

pub(super) fn interactive_desktop() -> bool {
    let default = w!("Default");
    let mut name = [0u16; 8];
    // SAFETY: The input desktop handle is closed exactly once; the name buffer is
    // writable and sized in bytes as required by GetUserObjectInformationW.
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return false;
        };
        let result = GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        );
        let _ = CloseDesktop(desktop);
        result.is_ok() && name[..7] == *default.as_wide()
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

/// The user's Documents folder (wherever Windows or OneDrive keeps it).
pub(super) fn documents_dir() -> Option<std::path::PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };

    // SAFETY: the returned buffer is copied and then freed exactly once with CoTaskMemFree.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok().map(std::path::PathBuf::from);
        CoTaskMemFree(Some(path.as_ptr().cast()));
        folder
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
