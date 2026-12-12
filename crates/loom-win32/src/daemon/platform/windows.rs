use std::{cell::RefCell, collections::HashMap, mem::size_of};

use loom_config::Config;
use loom_core::{Placement, Rect, WindowId};
use windows::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM},
    Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
        DwmSetWindowAttribute,
    },
    System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
        GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow,
        WM_CLOSE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_THICKFRAME,
    },
};
use windows::core::{BOOL, PWSTR};

use super::super::{
    WindowMeta,
    decisions::{WindowFacts, fit_on_screen, manageable, parking_position},
};
use super::{monitors, os_error};
use crate::Result;

pub(super) const DEFAULT_BORDER: u32 = 0xffff_ffff;

pub(super) struct Candidate {
    pub meta: WindowMeta,
    pub original: Original,
    pub workspace: Option<String>,
    pub width: Option<f32>,
}

#[derive(Clone, Copy)]
pub(super) struct Original {
    rect: Rect,
    pid: u32,
}

thread_local! {
    static ORIGINALS: RefCell<HashMap<WindowId, Original>> = RefCell::default();
}

pub(super) struct RestoreOnExit;

impl Drop for RestoreOnExit {
    fn drop(&mut self) {
        restore_all();
    }
}

/// Set once every managed window has been put back on screen.
pub(super) static RESTORED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn restore_all() {
    let originals = ORIGINALS.with(|entries| std::mem::take(&mut *entries.borrow_mut()));
    for (id, original) in originals {
        restore(id, original, true);
    }
    RESTORED.store(true, std::sync::atomic::Ordering::Release);
}

pub(super) fn remember(id: WindowId, original: Original) {
    ORIGINALS.with(|entries| {
        let mut entries = entries.borrow_mut();
        let entry = entries.entry(id).or_insert(original);
        if entry.pid != original.pid {
            *entry = original;
        }
    });
}

pub(super) fn release(id: WindowId, restore_window: bool) {
    let original = ORIGINALS.with(|entries| entries.borrow_mut().remove(&id));
    if let Some(original) = original
        && restore_window
    {
        restore(id, original, false);
    }
}

fn restore(id: WindowId, original: Original, restore_minimized: bool) {
    let window = hwnd(id);
    // SAFETY: all queries accept handles from EnumWindows or a WinEvent; PID guards stale handles.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid != original.pid {
            return;
        }
        border(id, DEFAULT_BORDER);
        let iconic = IsIconic(window).as_bool();
        if iconic && !restore_minimized {
            return;
        }
        if iconic || (IsWindowVisible(window).as_bool() && IsZoomed(window).as_bool()) {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
    }
    let area = monitors::nearest_area(original.rect);
    let rect = fit_on_screen(original.rect, area);
    if let Err(error) = move_window(window, rect, false) {
        log::warn!("could not restore a managed window: {error}");
    }
}

pub(super) fn all() -> Result<Vec<WindowId>> {
    let mut ids = Vec::<WindowId>::new();
    // SAFETY: EnumWindows runs the callback synchronously with a pointer to the live vector.
    unsafe { EnumWindows(Some(collect), LPARAM(&mut ids as *mut _ as isize)) }
        .map_err(|error| os_error(error.to_string()))?;
    Ok(ids)
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: all passes a mutable vector that remains valid until enumeration returns.
    unsafe { &mut *(data.0 as *mut Vec<WindowId>) }.push(id(window));
    true.into()
}

pub(super) fn inspect(id: WindowId, config: &Config) -> Option<Candidate> {
    let window = hwnd(id);
    // SAFETY: queries validate window handles and only write into the supplied buffers.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(window, Some(&mut pid)) == 0
            || GetAncestor(window, GA_ROOT) != window
        {
            return None;
        }
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        let ex_style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        let mut cloaked = 0_u32;
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        let mut class = [0; 256];
        let class_len = GetClassNameW(window, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..class_len]);
        let mut title = vec![0; GetWindowTextLengthW(window).max(0) as usize + 1];
        let title_len = GetWindowTextW(window, &mut title).max(0) as usize;
        let title = String::from_utf16_lossy(&title[..title_len]);
        let mut facts = WindowFacts {
            visible: IsWindowVisible(window).as_bool(),
            cloaked: cloaked != 0,
            owned: GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
            tool: ex_style & WS_EX_TOOLWINDOW.0 != 0,
            no_activate: ex_style & WS_EX_NOACTIVATE.0 != 0,
            resizable: style & WS_THICKFRAME.0 != 0,
            own_process: pid == GetCurrentProcessId(),
            class: &class,
            title: &title,
            float: false,
        };
        if !manageable(&facts) {
            return None;
        }
        let process_path = process_path(pid);
        let rules = config.match_rules(&process_path, &class, &title);
        facts.float = rules.float.unwrap_or(false);
        if !manageable(&facts) {
            return None;
        }
        Some(Candidate {
            meta: WindowMeta {
                title,
                process_path,
            },
            original: Original {
                rect: window_rect(window)?,
                pid,
            },
            workspace: rules.workspace.map(str::to_owned),
            width: rules.width,
        })
    }
}

fn process_path(pid: u32) -> String {
    // SAFETY: the process handle is query-only, the buffer has the advertised capacity,
    // and the handle is closed after the query.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut path = vec![0; 32768];
        let mut len = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        if result.is_ok() {
            String::from_utf16_lossy(&path[..len as usize])
        } else {
            String::new()
        }
    }
}

pub(super) fn minimized(id: WindowId) -> bool {
    // SAFETY: IsIconic accepts an HWND and returns false for invalid handles.
    unsafe { IsIconic(hwnd(id)).as_bool() }
}

pub(super) fn apply(placement: Placement, screen: Rect) {
    let window = hwnd(placement.id);
    // SAFETY: these calls operate on the managed HWND, with no borrowed Windows memory.
    unsafe {
        if IsIconic(window).as_bool() {
            return;
        }
        if IsZoomed(window).as_bool() {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
    }
    if super::events::ending_session() {
        return;
    }
    let result = if placement.visible {
        move_window(window, from_visible_frame(window, placement.rect), false)
    } else {
        let (x, y) = parking_position(screen);
        move_window(window, Rect::new(x, y, 0, 0), true)
    };
    if let Err(error) = result {
        log::debug!("could not place a managed window: {error}");
    }
}

fn from_visible_frame(window: HWND, target: Rect) -> Rect {
    let Some(outer) = window_rect(window) else {
        return target;
    };
    let mut frame = RECT::default();
    // SAFETY: EXTENDED_FRAME_BOUNDS writes a RECT of the advertised size.
    let result = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut frame as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if result.is_err() {
        return target;
    }
    let frame = monitors::rect(frame);
    Rect::new(
        target.x + outer.x - frame.x,
        target.y + outer.y - frame.y,
        (target.w + outer.w - frame.w).max(1),
        (target.h + outer.h - frame.h).max(1),
    )
}

fn window_rect(window: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: GetWindowRect writes one RECT when it succeeds.
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(monitors::rect(rect))
}

fn move_window(window: HWND, target: Rect, position_only: bool) -> windows::core::Result<()> {
    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
    if position_only {
        flags |= SWP_NOSIZE;
    }
    if window_rect(window).is_some_and(|r| {
        r.x == target.x
            && r.y == target.y
            && (position_only || (r.w == target.w && r.h == target.h))
    }) {
        return Ok(());
    }
    // SAFETY: SetWindowPos validates the HWND; flags avoid activation and reordering.
    unsafe { SetWindowPos(window, None, target.x, target.y, target.w, target.h, flags) }
}

pub(super) fn close(id: WindowId) {
    // SAFETY: WM_CLOSE has no payload pointers; stale window handles are rejected.
    if let Err(error) = unsafe { PostMessageW(Some(hwnd(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
        log::warn!("could not close a managed window: {error}");
    }
}

pub(super) fn border(id: WindowId, color: u32) {
    // SAFETY: DWM reads one DWORD; unsupported Windows versions can reject the attribute.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd(id),
            DWMWA_BORDER_COLOR,
            (&color as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    };
}

pub(super) fn id(window: HWND) -> WindowId {
    WindowId(window.0 as usize as u64)
}
pub(super) fn hwnd(id: WindowId) -> HWND {
    HWND(id.0 as usize as *mut _)
}
