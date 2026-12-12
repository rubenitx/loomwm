use std::{cell::RefCell, collections::HashMap, mem::size_of};

use loom_config::Config;
use loom_core::{FloatingMode, Placement, Rect, WindowId};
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
        GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible,
        IsZoomed, PostMessageW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowPos, ShowWindow, WM_CLOSE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_THICKFRAME,
    },
};
use windows::core::{BOOL, PWSTR};

use super::super::{
    WindowMeta,
    decisions::{
        WindowFacts, centered_float, contains_center, fit_on_screen, manageable, parking_position,
    },
};
use super::{monitors, os_error};
use crate::Result;

pub(super) const DEFAULT_BORDER: u32 = 0xffff_ffff;

pub(super) struct Candidate {
    pub meta: WindowMeta,
    pub original: Original,
    pub workspace: Option<String>,
    pub width: Option<f32>,
    pub floating: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Original {
    pub(super) rect: Rect,
    pub(super) pid: u32,
    topmost: bool,
}

struct Tracked {
    original: Original,
    floating: Option<Floating>,
    quake: bool,
    raised: bool,
}

struct Floating {
    rect: Rect,
    last_area: Option<Rect>,
    parked: bool,
}

impl Floating {
    fn new(rect: Rect) -> Self {
        Self {
            rect,
            last_area: None,
            parked: false,
        }
    }
}

thread_local! {
    static ORIGINALS: RefCell<HashMap<WindowId, Tracked>> = RefCell::default();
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

pub(super) fn remember(id: WindowId, original: Original, floating: bool) {
    ORIGINALS.with(|entries| {
        let mut entries = entries.borrow_mut();
        let tracked = || Tracked {
            original,
            floating: floating.then(|| Floating::new(original.rect)),
            quake: false,
            raised: false,
        };
        let entry = entries.entry(id).or_insert_with(tracked);
        if entry.original.pid != original.pid {
            *entry = tracked();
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

fn restore(id: WindowId, tracked: Tracked, restore_minimized: bool) {
    let window = hwnd(id);
    // SAFETY: all queries accept handles from EnumWindows or a WinEvent; PID guards stale handles.
    let iconic = unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid != tracked.original.pid {
            return;
        }
        border(id, DEFAULT_BORDER);
        if tracked.raised {
            let _ = set_topmost(window, false);
        }
        let iconic = IsIconic(window).as_bool();
        if iconic && !restore_minimized {
            return;
        }
        if iconic || (IsWindowVisible(window).as_bool() && IsZoomed(window).as_bool()) {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
        iconic
    };
    let rect = tracked.floating.map_or(tracked.original.rect, |floating| {
        if tracked.quake || floating.parked || iconic {
            floating.rect
        } else {
            window_rect(window).unwrap_or(floating.rect)
        }
    });
    let area = monitors::nearest_area(rect);
    let rect = fit_on_screen(rect, area);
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
        let facts = WindowFacts {
            visible: IsWindowVisible(window).as_bool(),
            cloaked: cloaked != 0,
            owned: GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
            tool: ex_style & WS_EX_TOOLWINDOW.0 != 0,
            no_activate: ex_style & WS_EX_NOACTIVATE.0 != 0,
            resizable: style & WS_THICKFRAME.0 != 0,
            own_process: pid == GetCurrentProcessId(),
            class: &class,
            title: &title,
            ignore: false,
        };
        if !manageable(&facts) {
            return None;
        }
        let process_path = process_path(pid);
        let rules = config.match_rules(&process_path, &class, &title);
        if !manageable(&WindowFacts {
            ignore: rules.ignore.unwrap_or(false),
            ..facts
        }) {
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
                topmost: ex_style & WS_EX_TOPMOST.0 != 0,
            },
            workspace: rules.workspace.map(str::to_owned),
            width: rules.width,
            floating: rules.float.unwrap_or(false),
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

pub(super) fn restore_minimized(id: WindowId) {
    if minimized(id) {
        // SAFETY: this restores a managed HWND without activating it before placement.
        let _ = unsafe { ShowWindow(hwnd(id), SW_SHOWNOACTIVATE) };
    }
}

pub(super) fn apply(placement: Placement, screen: Rect, mode: FloatingMode) {
    let window = hwnd(placement.id);
    if super::events::ending_session() {
        return;
    }
    let result = ORIGINALS.with(|entries| {
        let mut entries = entries.borrow_mut();
        let Some(tracked) = entries.get_mut(&placement.id) else {
            return Ok(());
        };
        let minimized = minimized(placement.id);
        if mode == FloatingMode::Quake {
            return apply_quake(window, tracked, placement, screen, minimized);
        }
        if minimized {
            return Ok(());
        }
        if placement.floating {
            let scratchpad = mode == FloatingMode::Scratchpad;
            if let Some(floating) = &mut tracked.floating {
                if !placement.visible {
                    unmaximize(window);
                }
                apply_floating(window, floating, placement, screen, false, scratchpad)
            } else {
                unmaximize(window);
                let rect = window_rect(window).unwrap_or(tracked.original.rect);
                let rect = if scratchpad {
                    rect
                } else {
                    centered_float(rect, placement.rect)
                };
                let mut floating = Floating::new(rect);
                apply_floating(window, &mut floating, placement, screen, true, scratchpad)?;
                tracked.floating = Some(floating);
                Ok(())
            }
        } else {
            tracked.floating = None;
            unmaximize(window);
            if placement.visible {
                move_window(window, from_visible_frame(window, placement.rect), false)
            } else {
                park(window, screen)
            }
        }
    });
    if let Err(error) = result {
        log::debug!("could not place a managed window: {error}");
    }
}

fn apply_quake(
    window: HWND,
    tracked: &mut Tracked,
    placement: Placement,
    screen: Rect,
    minimized: bool,
) -> windows::core::Result<()> {
    tracked.quake = true;
    if !placement.visible || minimized {
        if tracked.raised {
            set_topmost(window, false)?;
            tracked.raised = false;
        }
        if !minimized {
            unmaximize(window);
            park(window, screen)?;
        }
        return Ok(());
    }

    unmaximize(window);
    move_window(window, from_visible_frame(window, placement.rect), false)?;
    if !tracked.raised && !tracked.original.topmost {
        set_topmost(window, true)?;
        tracked.raised = true;
    }
    Ok(())
}

fn set_topmost(window: HWND, topmost: bool) -> windows::core::Result<()> {
    let order = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    // SAFETY: SetWindowPos validates the managed HWND; this changes only its Z-order.
    unsafe {
        SetWindowPos(
            window,
            Some(order),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
}

fn unmaximize(window: HWND) {
    // SAFETY: these calls operate on a managed HWND and borrow no Windows memory.
    unsafe {
        if IsZoomed(window).as_bool() {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
    }
}

fn park(window: HWND, screen: Rect) -> windows::core::Result<()> {
    let (x, y) = parking_position(screen);
    move_window(window, Rect::new(x, y, 0, 0), true)
}

fn apply_floating(
    window: HWND,
    floating: &mut Floating,
    placement: Placement,
    screen: Rect,
    center: bool,
    recenter: bool,
) -> windows::core::Result<()> {
    if !floating.parked && !center {
        floating.rect = window_rect(window).unwrap_or(floating.rect);
    }
    if !placement.visible {
        park(window, screen)?;
        floating.parked = true;
        return Ok(());
    }

    let area_changed = floating.last_area != Some(placement.rect);
    let fit = area_changed && !contains_center(placement.rect, floating.rect);
    if center || floating.parked || fit {
        let target = if recenter && (center || floating.parked || area_changed) {
            centered_float(floating.rect, placement.rect)
        } else if fit {
            fit_on_screen(floating.rect, placement.rect)
        } else {
            floating.rect
        };
        move_window(window, target, false)?;
        floating.rect = window_rect(window).unwrap_or(target);
    }
    floating.parked = false;
    floating.last_area = Some(placement.rect);
    Ok(())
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
