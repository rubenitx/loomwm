use std::{
    cell::Cell,
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

use loom_core::{MonitorId, Rect, WindowId};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
        },
        UI::{
            Shell::{
                ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED,
                ABN_FULLSCREENAPP, ABN_POSCHANGED, APPBARDATA, DefSubclassProc,
                RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass,
            },
            WindowsAndMessaging::{
                GetWindowRect, RegisterWindowMessageW, SWP_HIDEWINDOW, SWP_NOACTIVATE,
                SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, WM_APP, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_NCDESTROY,
            },
        },
    },
    core::w,
};

use crate::{
    BarModel,
    appbar_position::{WorkChanges, needs_setpos},
    updates::Latest,
};

use super::native::foreground;

const CALLBACK: u32 = WM_APP + 31;
const SUBCLASS: usize = 2;

#[derive(Default)]
struct Registrations {
    stopped: bool,
    windows: HashSet<usize>,
}

fn registrations() -> std::sync::MutexGuard<'static, Registrations> {
    static REGISTERED: OnceLock<Mutex<Registrations>> = OnceLock::new();
    REGISTERED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Also used by the process-exit fallback, which cannot depend on GPUI pumping messages.
pub(crate) fn shutdown() {
    let windows = {
        let mut registrations = registrations();
        registrations.stopped = true;
        std::mem::take(&mut registrations.windows)
    };
    for hwnd in windows {
        shell(ABM_REMOVE, &mut data(HWND(hwnd as _)));
    }
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: CALLBACK,
        uEdge: ABE_TOP,
        ..Default::default()
    }
}

fn shell(message: u32, data: &mut APPBARDATA) -> bool {
    let name = match message {
        ABM_NEW => "ABM_NEW",
        ABM_QUERYPOS => "ABM_QUERYPOS",
        ABM_SETPOS => "ABM_SETPOS",
        ABM_REMOVE => "ABM_REMOVE",
        ABM_WINDOWPOSCHANGED => "ABM_WINDOWPOSCHANGED",
        _ => "unknown",
    };
    let hwnd = data.hWnd;
    let requested = data.rc;
    let callback = data.uCallbackMessage;
    log::debug!("appbar {name} hwnd={hwnd:?} callback={callback:#x} requested={requested:?}");
    let removing = (message == ABM_REMOVE).then(Instant::now);
    // SAFETY: data is a sized, initialized, writable shell request with an opaque HWND.
    let result = unsafe { SHAppBarMessage(message, data) };
    if let Some(start) = removing {
        log::info!(
            "appbar unregister: hwnd={hwnd:?} elapsed_ms={} result={result:#x}",
            start.elapsed().as_millis()
        );
    }
    let returned = data.rc;
    log::debug!(
        "appbar {name} hwnd={hwnd:?} requested={requested:?} returned={returned:?} result={result:#x}"
    );
    result != 0
}

fn remove(hwnd: HWND) {
    if registrations().windows.remove(&(hwnd.0 as usize)) {
        shell(ABM_REMOVE, &mut data(hwnd));
    }
}

fn reserve(
    hwnd: HWND,
    desired: Rect,
    previous: Option<Rect>,
    work: Option<Rect>,
) -> Option<(Rect, bool)> {
    let mut registrations = registrations();
    if registrations.stopped {
        log::debug!(
            "appbar registration skipped after shutdown: hwnd={hwnd:?} desired={desired:?}"
        );
        return None;
    }
    let mut data = data(hwnd);
    let key = hwnd.0 as usize;
    let newly_registered = !registrations.windows.contains(&key);
    if newly_registered {
        if !shell(ABM_NEW, &mut data) {
            return None;
        }
        registrations.windows.insert(key);
    }
    data.rc = RECT {
        left: desired.x,
        top: desired.y,
        right: desired.right(),
        bottom: desired.bottom(),
    };
    // The query may move the edge to accommodate other AppBars. Reinstate our thickness.
    if shell(ABM_QUERYPOS, &mut data) {
        data.rc.bottom = data.rc.top.saturating_add(desired.h);
        // A rectangle from an older registration is never proof of a SETPOS in this one.
        let previous = if newly_registered { None } else { previous };
        let setpos = needs_setpos(previous, rect(data.rc), work);
        if !setpos {
            log::debug!("appbar ABM_SETPOS skipped: hwnd={hwnd:?} unchanged={previous:?}");
        }
        if !setpos || shell(ABM_SETPOS, &mut data) {
            let placed = rect(data.rc);
            if placed.w > 0 && placed.h > 0 {
                return Some((placed, newly_registered));
            }
        }
    }
    registrations.windows.remove(&key);
    shell(ABM_REMOVE, &mut data);
    None
}

fn rect(rc: RECT) -> Rect {
    Rect::new(rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top)
}

fn work_area(monitor: MonitorId) -> Option<Rect> {
    let monitor = HMONITOR(monitor.0 as usize as _);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The monitor comes from the current display snapshot; info is sized and writable.
    unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() }.then(|| rect(info.rcWork))
}

struct Notifications {
    wake: Arc<Latest<()>>,
    reposition: Cell<bool>,
    explorer_restarted: Cell<bool>,
    fullscreen: Cell<Option<HWND>>,
    destroyed: Cell<bool>,
    taskbar_created: u32,
}

pub(super) struct AppBar {
    hwnd: HWND,
    events: Box<Notifications>,
    desired: Option<Rect>,
    reserved: Option<Rect>,
    placed: Option<(Rect, bool)>,
    work_changes: WorkChanges,
}

impl AppBar {
    pub fn new(hwnd: HWND, wake: Arc<Latest<()>>) -> Option<Self> {
        static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
        let events = Box::new(Notifications {
            wake,
            reposition: Cell::new(false),
            explorer_restarted: Cell::new(false),
            fullscreen: Cell::default(),
            destroyed: Cell::new(false),
            // SAFETY: The system broadcast uses a static NUL-terminated name.
            taskbar_created: *TASKBAR_CREATED
                .get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }),
        });
        // SAFETY: AppBar owns the boxed data until the subclass is removed or the HWND is destroyed.
        unsafe {
            SetWindowSubclass(
                hwnd,
                Some(callback),
                SUBCLASS,
                (&raw const *events) as usize,
            )
        }
        .as_bool()
        .then(|| Self {
            hwnd,
            events,
            desired: None,
            reserved: None,
            placed: None,
            work_changes: WorkChanges::default(),
        })
    }

    pub fn sync(
        &mut self,
        monitor: MonitorId,
        bounds: Rect,
        desired: Rect,
        model: &BarModel,
    ) -> windows::core::Result<Option<Option<i32>>> {
        let reset = self.events.explorer_restarted.replace(false);
        let geometry_changed = self.desired != Some(desired);
        let mut report = None;
        let mut negotiation = None;
        if self.desired.is_none() {
            log::debug!(
                "appbar first placement: monitor={monitor:?} hwnd={:?} bounds={bounds:?} desired={desired:?}",
                self.hwnd
            );
            // GPUI defers native placement for hidden windows. The shell can use
            // the HWND's current monitor, so move it before negotiating an edge.
            position(self.hwnd, desired, true)?;
        }
        if reset {
            remove(self.hwnd);
            self.reserved = None;
        }
        let reposition = self.events.reposition.replace(false);
        let work = if reposition || geometry_changed || reset {
            work_area(monitor)
        } else {
            None
        };
        if geometry_changed || reset || (reposition && self.work_changes.changed(work)) {
            log::debug!(
                "appbar negotiate: monitor={monitor:?} hwnd={:?} desired={desired:?} rcWork={work:?} explorer_restarted={reset}",
                self.hwnd
            );
            let previous = self.reserved;
            let reserved = reserve(self.hwnd, desired, previous, work);
            self.reserved = reserved.map(|(rect, _)| rect);
            negotiation = Some(reserved.is_some_and(|(_, registered)| registered));
            self.desired = Some(desired);
            if self.reserved.is_none() && (geometry_changed || previous.is_some() || reset) {
                log::warn!("could not reserve the Windows work area on {monitor:?}");
            }
            if self.reserved != previous || geometry_changed || reset {
                report = Some(self.reserved.map(|rect| rect.bottom()));
            }
        }
        let rect = self.reserved.unwrap_or_else(|| {
            let shell = work.or_else(|| work_area(monitor)).unwrap_or(desired);
            Rect::new(shell.x, shell.y, shell.w, desired.h.min(shell.h))
        });
        let hidden = self.hide_for_fullscreen(monitor, bounds, model);
        if self.placed != Some((rect, hidden)) {
            position(self.hwnd, rect, hidden)?;
            self.placed = Some((rect, hidden));
            if self.reserved.is_some() {
                shell(ABM_WINDOWPOSCHANGED, &mut data(self.hwnd));
            }
        }
        if let Some(newly_registered) = negotiation {
            let work = work_area(monitor);
            if newly_registered {
                log::info!(
                    "appbar registered: monitor={monitor:?} hwnd={:?} bar={rect:?} rcWork={work:?}",
                    self.hwnd
                );
            }
            if self
                .work_changes
                .record(work, self.reserved, newly_registered)
            {
                self.events.reposition.set(true);
                self.events.wake.set(Ok(Some(())));
            }
        }
        Ok(report)
    }

    fn hide_for_fullscreen(&self, monitor: MonitorId, bounds: Rect, model: &BarModel) -> bool {
        let Some(source) = self.events.fullscreen.get() else {
            return false;
        };
        let source = if source.is_invalid() {
            foreground()
        } else {
            source
        };
        let mut frame = RECT::default();
        // SAFETY: The APIs validate the opaque HWND and GetWindowRect receives writable storage.
        let covers_monitor = unsafe {
            MonitorFromWindow(source, MONITOR_DEFAULTTONULL).0 as usize as u64 == monitor.0
                && GetWindowRect(source, &mut frame).is_ok()
                && frame.left <= bounds.x
                && frame.top <= bounds.y
                && frame.right >= bounds.right()
                && frame.bottom >= bounds.bottom()
        };
        if covers_monitor {
            self.events.fullscreen.set(Some(source));
        }
        covers_monitor
            && !model
                .windows
                .contains_key(&WindowId(source.0 as usize as u64))
    }

    pub fn destroyed(&self) -> bool {
        self.events.destroyed.get()
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        remove(self.hwnd);
        if !self.destroyed() {
            // SAFETY: The subclass was installed on this thread and its data is still alive.
            let _ = unsafe { RemoveWindowSubclass(self.hwnd, Some(callback), SUBCLASS) };
        }
    }
}

fn position(hwnd: HWND, rect: Rect, hidden: bool) -> windows::core::Result<()> {
    // SAFETY: Placement runs on the HWND's thread, outside any GPUI update borrow.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            SWP_NOACTIVATE
                | SWP_NOZORDER
                | if hidden {
                    SWP_HIDEWINDOW
                } else {
                    SWP_SHOWWINDOW
                },
        )
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: The AppBar keeps the data alive while its subclass is installed.
    let events = unsafe { &*(data as *const Notifications) };
    let wake = match msg {
        CALLBACK if wp.0 == ABN_FULLSCREENAPP as usize => {
            events.fullscreen.set((lp.0 != 0).then(HWND::default));
            true
        }
        CALLBACK if wp.0 == ABN_POSCHANGED as usize => {
            events.reposition.set(true);
            true
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            events.reposition.set(true);
            true
        }
        WM_NCDESTROY => {
            events.destroyed.set(true);
            true
        }
        _ if msg != 0 && msg == events.taskbar_created => {
            events.explorer_restarted.set(true);
            events.fullscreen.set(None);
            true
        }
        _ => false,
    };
    if wake {
        events.wake.set(Ok(Some(())));
    }
    if msg == CALLBACK {
        LRESULT(0)
    } else {
        // SAFETY: Forward unmodified arguments within this active subclass callback.
        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }
}
