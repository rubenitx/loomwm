use std::{
    collections::{HashMap, hash_map::Entry},
    time::Instant,
};

use loom_core::{MonitorId, MonitorInfo, Rect, WindowId};
use windows::{
    Win32::{
        Foundation::{COLORREF, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            BLACK_BRUSH, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MonitorFromWindow,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDNEXT, GWL_EXSTYLE, GetWindow,
            GetWindowLongPtrW, HWND_NOTOPMOST, IsWindowVisible, LWA_ALPHA, RegisterClassW, SW_HIDE,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
            SetWindowPos, ShowWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::{Error, Result as WinResult, w},
};

use super::windows as managed;
use crate::{daemon::decisions::DimRetry, window_process};

#[derive(Default)]
pub(super) struct Overlays(HashMap<MonitorId, Result<Overlay, DimRetry>>);

impl Overlays {
    pub fn sync(&mut self, monitors: &[MonitorInfo], target: Option<(WindowId, u8)>) {
        self.0
            .retain(|id, _| monitors.iter().any(|monitor| monitor.id == *id));
        let Some((id, alpha)) = target else {
            for overlay in self.0.values_mut().filter_map(|entry| entry.as_mut().ok()) {
                overlay.hide();
            }
            return;
        };
        let foreground = managed::hwnd(id);
        let anchor = self.anchor(foreground);
        // SAFETY: The foreground HWND is an opaque handle validated by Win32.
        let focused_monitor = unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST) };
        let focused = MonitorId(focused_monitor.0 as usize as u64);
        // Place the foreground monitor's overlay last so it is adjacent to its anchor.
        let ordered = monitors
            .iter()
            .filter(|monitor| monitor.id != focused)
            .chain(monitors.iter().filter(|monitor| monitor.id == focused));
        let now = Instant::now();
        for monitor in ordered {
            let entry = match self.0.entry(monitor.id) {
                Entry::Occupied(entry) => {
                    let entry = entry.into_mut();
                    if entry.as_ref().is_err_and(|retry| retry.ready(now)) {
                        *entry = Overlay::create().map_err(|_| DimRetry::after_failure(now));
                    }
                    entry
                }
                Entry::Vacant(entry) => entry.insert(Overlay::create().map_err(|error| {
                    log::warn!("could not create dim overlay for {:?}: {error}", monitor.id);
                    DimRetry::after_failure(now)
                })),
            };
            let Ok(overlay) = entry else { continue };
            if let Err(error) = overlay.place(anchor, monitor.bounds, alpha) {
                overlay.hide();
                log::debug!("could not position dim overlay: {error}");
            }
        }
    }

    fn anchor(&self, foreground: HWND) -> HWND {
        let mut anchor = foreground;
        let mut next = foreground;
        // A topmost foreground can lift the dim overlay over our non-activating bar.
        // Leave any own topmost UI already below that foreground above the dim layer.
        // Bound the walk because HWNDs may disappear or change order between queries.
        for _ in 0..1024 {
            if !is_topmost(next) {
                break;
            }
            // SAFETY: These queries accept HWNDs and do not write caller memory.
            let Ok(window) = (unsafe { GetWindow(next, GW_HWNDNEXT) }) else {
                break;
            };
            next = window;
            if !is_topmost(window) {
                break;
            }
            if window_process::is_own(window)
                && unsafe { IsWindowVisible(window).as_bool() }
                && !self
                    .0
                    .values()
                    .any(|entry| entry.as_ref().is_ok_and(|overlay| overlay.hwnd == window))
            {
                anchor = window;
            }
        }
        anchor
    }
}

fn is_topmost(hwnd: HWND) -> bool {
    // SAFETY: GetWindowLongPtrW validates the handle and reads one style value.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 }
}

struct Overlay {
    hwnd: HWND,
    alpha: u8,
    visible: bool,
}

impl Overlay {
    fn create() -> WinResult<Self> {
        let class = w!("LoomwmDimOverlay");
        // SAFETY: The class name and default procedure are static; the background is a stock
        // brush owned by GDI. This thread owns the resulting top-level window.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&window_class) == 0 {
                let error = Error::from_thread();
                if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    return Err(error);
                }
            }
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?
        };
        Ok(Self {
            hwnd,
            alpha: 0,
            visible: false,
        })
    }

    fn place(&mut self, anchor: HWND, rect: Rect, alpha: u8) -> WinResult<()> {
        // SAFETY: The overlay HWND is owned by this thread. Win32 validates the anchor HWND.
        unsafe {
            if self.alpha != alpha {
                SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA)?;
                self.alpha = alpha;
            }
            if is_topmost(self.hwnd) && !is_topmost(anchor) {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_NOTOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )?;
            }
            SetWindowPos(
                self.hwnd,
                Some(anchor),
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        }
        self.visible = true;
        Ok(())
    }

    fn hide(&mut self) {
        if self.visible {
            // SAFETY: This thread owns the overlay window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.visible = false;
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Forward the original arguments from the Win32 window procedure.
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: This is the unique owner of the window and runs on its creating thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
