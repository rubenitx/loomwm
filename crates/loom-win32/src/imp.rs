use loom_core::{Placement, Rect, WindowId};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible, SPI_GETWORKAREA,
    SWP_NOACTIVATE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos,
    SystemParametersInfoW, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use crate::{Error, ManagedWindow, Result};

/// Visible, titled, un-owned, non-tool, non-minimized top-level windows.
pub fn tileable_windows() -> Result<Vec<ManagedWindow>> {
    let mut found: Vec<ManagedWindow> = Vec::new();
    // SAFETY: the callback only runs during this call and receives a pointer
    // to `found`, which outlives it.
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(&mut found as *mut Vec<ManagedWindow> as isize),
        )
    }
    .map_err(|e| Error::Os(e.to_string()))?;
    Ok(found)
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the `&mut Vec` passed by `tileable_windows`.
    let found = unsafe { &mut *(lparam.0 as *mut Vec<ManagedWindow>) };
    if let Some(window) = inspect(hwnd) {
        found.push(window);
    }
    BOOL::from(true)
}

fn inspect(hwnd: HWND) -> Option<ManagedWindow> {
    if crate::window_process::is_own(hwnd) {
        return None;
    }
    // SAFETY: the queries validate the HWND and only write into the supplied buffers.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return None;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len == 0 {
            return None;
        }
        let mut buffer = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer);
        let title = String::from_utf16_lossy(&buffer[..copied as usize]);

        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        Some(ManagedWindow {
            id: WindowId(hwnd.0 as usize as u64),
            title,
            rect: from_rect(rect),
        })
    }
}

/// Work area of the primary monitor (screen minus the taskbar).
pub fn primary_work_area() -> Result<Rect> {
    let mut rect = RECT::default();
    // SAFETY: SPI_GETWORKAREA writes exactly one RECT into the pointer.
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .map_err(|e| Error::Os(e.to_string()))?;
    Ok(from_rect(rect))
}

/// Moves every window to its computed rectangle. Off-screen windows are
/// parked where the layout put them; hiding them is a later milestone.
pub fn apply(placements: &[Placement]) -> Result<()> {
    for placement in placements {
        let hwnd = HWND(placement.id.0 as usize as *mut _);
        if crate::window_process::is_own(hwnd) {
            continue;
        }
        let Rect { x, y, w, h } = placement.rect;
        // SAFETY: a stale HWND makes SetWindowPos fail, which we report.
        unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) }
            .map_err(|e| Error::Os(e.to_string()))?;
    }
    Ok(())
}

fn from_rect(rect: RECT) -> Rect {
    Rect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}

pub fn show_notice(title: &str, text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
    };
    use windows::core::HSTRING;

    let (title, text) = (HSTRING::from(title), HSTRING::from(text));
    std::thread::spawn(move || {
        // SAFETY: both strings are valid, NUL-terminated and live for the call.
        unsafe {
            MessageBoxW(
                None,
                &text,
                &title,
                MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
            )
        };
    });
}
