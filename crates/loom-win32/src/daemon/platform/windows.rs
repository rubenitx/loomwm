use std::{
    cell::RefCell,
    collections::HashMap,
    mem::size_of,
    time::{Duration, Instant},
};

use loom_config::{Config, RuleMatch};
use loom_core::{FloatingMode, MonitorInfo, Placement, Rect, WindowId};
use windows::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM},
    Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
        DwmSetWindowAttribute,
    },
    System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, EnumWindows, GA_ROOT, GW_OWNER,
        GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetWindow, GetWindowLongW,
        GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
        SET_WINDOW_POS_FLAGS, SPI_GETCLIENTAREAANIMATION, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS,
        SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos, ShowWindow, SystemParametersInfoW,
        WM_CLOSE, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        WS_THICKFRAME,
    },
};
use windows::core::{BOOL, PWSTR};

use super::super::{
    WindowMeta,
    animation::Motion,
    decisions::{
        WindowFacts, centered_float, contains_center, entering_float_rect, fit_on_screen,
        manageable, parking_position, restoration_move, still_parked,
    },
};
use super::{monitors, os_error};
use crate::{Result, window_process};

pub(super) const DEFAULT_BORDER: u32 = 0xffff_ffff;

pub(super) struct Candidate {
    pub meta: WindowMeta,
    pub original: Original,
    class: String,
}

impl Candidate {
    pub fn rules<'a>(&self, config: &'a Config) -> RuleMatch<'a> {
        config.match_rules(&self.meta.process_path, &self.class, &self.meta.title)
    }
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
    last_float_rect: Option<Rect>,
    quake: bool,
    raised: bool,
    motion: Motion,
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

/// Set once restoration and the bounded check for parked windows have run.
pub(super) static RESTORED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn restore_all() {
    let started = Instant::now();
    let originals = ORIGINALS.with(|entries| std::mem::take(&mut *entries.borrow_mut()));
    let total = originals.len();
    let screen = monitors::screen();
    let mut pending = Vec::new();
    for (id, original) in originals {
        let started = Instant::now();
        if let Some(movement) = restore(id, original, Some(screen)) {
            pending.push(movement);
        }
        log::debug!(
            "shutdown: restore HWND {} took {} ms",
            id.0,
            started.elapsed().as_millis()
        );
    }
    verify_restoration(screen, pending);
    log::info!(
        "shutdown: managed window restoration {} ms ({total} tracked)",
        started.elapsed().as_millis()
    );
    RESTORED.store(true, std::sync::atomic::Ordering::Release);
}

pub(super) fn remember(id: WindowId, original: Original, floating: bool) {
    ORIGINALS.with(|entries| {
        let mut entries = entries.borrow_mut();
        let tracked = || Tracked {
            original,
            floating: floating.then(|| Floating::new(original.rect)),
            last_float_rect: None,
            quake: false,
            raised: false,
            motion: Motion::default(),
        };
        let entry = entries.entry(id).or_insert_with(tracked);
        if entry.original.pid != original.pid {
            *entry = tracked();
        }
    });
}

pub(super) fn tracked(id: WindowId) -> bool {
    ORIGINALS.with(|entries| {
        entries
            .try_borrow()
            .is_ok_and(|entries| entries.contains_key(&id))
    }) && !minimized(id)
}

pub(super) fn release(id: WindowId, restore_window: bool) {
    let original = ORIGINALS.with(|entries| entries.borrow_mut().remove(&id));
    if let Some(original) = original
        && restore_window
    {
        restore(id, original, None);
    }
}

struct RestoreMove {
    id: WindowId,
    pid: u32,
    order: Option<HWND>,
    target: Rect,
    flags: SET_WINDOW_POS_FLAGS,
}

impl RestoreMove {
    fn submit(&self) {
        if let Err(error) =
            set_window_rect_with_order(hwnd(self.id), self.order, self.target, self.flags)
        {
            log::warn!("could not restore managed HWND {}: {error}", self.id.0);
        }
    }
}

fn verify_restoration(screen: Rect, mut pending: Vec<RestoreMove>) {
    if pending.is_empty() {
        return;
    }
    // One shared budget, not one sleep or timeout per HWND. Recheck ownership before
    // retrying so a window closed during shutdown does not count as a failed restore.
    let started = Instant::now();
    let retry_at = started + Duration::from_millis(50);
    let deadline = started + Duration::from_millis(120);
    let mut retried = false;
    loop {
        pending.retain(|movement| {
            let window = hwnd(movement.id);
            window_process::owner(window) == Some(movement.pid)
                && window_rect(window).is_none_or(|actual| still_parked(screen, actual))
        });
        let now = Instant::now();
        if pending.is_empty() || now >= deadline {
            break;
        }
        if !retried && now >= retry_at {
            for movement in &pending {
                if Instant::now() >= deadline {
                    break;
                }
                if window_process::owner(hwnd(movement.id)) == Some(movement.pid) {
                    movement.submit();
                }
            }
            retried = true;
        }
        std::thread::sleep(
            Duration::from_millis(10).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    log::info!(
        "shutdown: parked window verification {} ms ({} unverified)",
        started.elapsed().as_millis(),
        pending.len()
    );
    for movement in pending {
        let title = window_title(hwnd(movement.id));
        let exe = super::app_name(&process_path(movement.pid));
        log::warn!(
            "shutdown: window may still be parked: {exe} {title:?} (HWND {})",
            movement.id.0
        );
    }
}

fn restore(id: WindowId, tracked: Tracked, shutdown_screen: Option<Rect>) -> Option<RestoreMove> {
    let shutdown = shutdown_screen.is_some();
    let window = hwnd(id);
    if window_process::owner(window) != Some(tracked.original.pid) {
        return None;
    }
    border(id, DEFAULT_BORDER);
    if tracked.raised && !shutdown {
        let _ = set_topmost(window, false);
    }
    let iconic = minimized(id);
    if iconic && !shutdown {
        return None;
    }
    // SAFETY: These calls operate on the checked HWND and borrow no Windows memory.
    let reopening =
        iconic || unsafe { IsWindowVisible(window).as_bool() && IsZoomed(window).as_bool() };
    if reopening {
        // Finish the show transition before sampling a floating rect or setting its final
        // geometry. An asynchronous show could race with placement on the receiving thread.
        let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    }
    let actual = window_rect(window);
    let preferred = tracked.floating.map_or(tracked.original.rect, |floating| {
        if tracked.quake || floating.parked || iconic {
            floating.rect
        } else {
            actual.unwrap_or(floating.rect)
        }
    });
    let area = monitors::nearest_area(preferred);
    let target = restoration_move(actual, preferred, area, reopening && shutdown);
    let order = (shutdown && tracked.raised).then_some(HWND_NOTOPMOST);
    if target.is_none() && order.is_none() {
        return None;
    }
    let mut flags = SWP_NOACTIVATE;
    if order.is_none() {
        flags |= SWP_NOZORDER;
    }
    if target.is_none() {
        flags |= SWP_NOMOVE | SWP_NOSIZE;
    }
    if shutdown && !reopening {
        // Do not wait on another app's input queue during quit. Submit geometry and
        // removal of loomwm's topmost status together so they cannot race each other.
        flags |= SWP_ASYNCWINDOWPOS | SWP_NOSENDCHANGING;
    }
    let movement = RestoreMove {
        id,
        pid: tracked.original.pid,
        order,
        target: target.unwrap_or(preferred),
        flags,
    };
    movement.submit();
    let verify = !reopening
        && shutdown_screen
            .zip(actual)
            .is_some_and(|(screen, actual)| still_parked(screen, actual));
    verify.then_some(movement)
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

pub(super) fn title_matches(id: WindowId, previous: &str) -> bool {
    let mut title = [0; 256];
    // SAFETY: GetWindowTextW validates the HWND and writes within the supplied buffer.
    let length = unsafe { GetWindowTextW(hwnd(id), &mut title) }.max(0) as usize;
    length < title.len() - 1 && previous.encode_utf16().eq(title[..length].iter().copied())
}

pub(super) fn inspect(id: WindowId) -> Option<Candidate> {
    let window = hwnd(id);
    let pid = window_process::owner(window)?;
    // SAFETY: queries validate window handles and only write into the supplied buffers.
    unsafe {
        if GetAncestor(window, GA_ROOT) != window {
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
        let title = window_title(window);
        let facts = WindowFacts {
            visible: IsWindowVisible(window).as_bool(),
            cloaked: cloaked != 0,
            owned: GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
            tool: ex_style & WS_EX_TOOLWINDOW.0 != 0,
            no_activate: ex_style & WS_EX_NOACTIVATE.0 != 0,
            resizable: style & WS_THICKFRAME.0 != 0,
            captionless_popup: style & WS_POPUP.0 != 0 && style & WS_CAPTION.0 != WS_CAPTION.0,
            own_process: pid == window_process::current(),
            class: &class,
            title: &title,
        };
        if !manageable(&facts) {
            return None;
        }
        Some(Candidate {
            meta: WindowMeta {
                title,
                process_path: process_path(pid),
            },
            original: Original {
                rect: window_rect(window)?,
                pid,
                topmost: ex_style & WS_EX_TOPMOST.0 != 0,
            },
            class,
        })
    }
}

fn window_title(window: HWND) -> String {
    // SAFETY: These calls query a caption and write into the allocated UTF-16 buffer.
    unsafe {
        let mut title = vec![0; GetWindowTextLengthW(window).max(0) as usize + 1];
        let len = GetWindowTextW(window, &mut title).max(0) as usize;
        String::from_utf16_lossy(&title[..len])
    }
}

pub(super) fn process_path(pid: u32) -> String {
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

pub(super) struct PlacementPass<'a> {
    pub screen: Rect,
    pub monitors: &'a [MonitorInfo],
    pub now: Instant,
    pub duration: Duration,
}

impl PlacementPass<'_> {
    pub fn apply(&self, placement: Placement, mode: FloatingMode, fullscreen: bool) {
        let window = hwnd(placement.id);
        if super::events::ending_session() {
            return;
        }
        let result = ORIGINALS.with(|entries| {
            let mut entries = entries.borrow_mut();
            let Some(tracked) = entries.get_mut(&placement.id) else {
                return Ok(());
            };
            // A stale tracked HWND must not move a window that reused its handle.
            if window_process::owner(window) != Some(tracked.original.pid) {
                return Ok(());
            }
            let minimized = minimized(placement.id);
            let was_animating = tracked.motion.is_active();
            let animate = tracked
                .motion
                .update_visibility(placement.visible && !minimized, fullscreen);
            if mode == FloatingMode::Quake {
                return self.apply_quake(window, tracked, placement, minimized, animate);
            }
            if minimized {
                return Ok(());
            }
            if placement.floating {
                self.apply_floating(
                    window,
                    tracked,
                    placement,
                    mode == FloatingMode::Scratchpad,
                    animate,
                )
            } else {
                if let Some(floating) = tracked.floating.take() {
                    let actual = if floating.parked || was_animating {
                        None
                    } else {
                        window_rect(window)
                    };
                    tracked.last_float_rect = Some(actual.unwrap_or(floating.rect));
                }
                let restored = unmaximize(window);
                if placement.visible {
                    self.place(
                        window,
                        &mut tracked.motion,
                        from_visible_frame(window, placement.rect),
                        animate && !restored,
                    )
                } else {
                    park(window, self.screen)
                }
            }
        });
        if let Err(error) = result {
            log::debug!("could not place a managed window: {error}");
        }
    }

    fn place(
        &self,
        window: HWND,
        motion: &mut Motion,
        target: Rect,
        animate: bool,
    ) -> windows::core::Result<()> {
        let actual = if animate && !self.duration.is_zero() {
            window_rect(window).filter(|rect| {
                self.monitors
                    .iter()
                    .any(|monitor| monitor.bounds.intersects(rect))
            })
        } else {
            None
        };
        if let Some(target) = motion.place(actual, target, self.now, self.duration) {
            move_window(window, target, false)?;
        }
        Ok(())
    }

    fn apply_quake(
        &self,
        window: HWND,
        tracked: &mut Tracked,
        placement: Placement,
        minimized: bool,
        animate: bool,
    ) -> windows::core::Result<()> {
        tracked.quake = true;
        if !placement.visible || minimized {
            if tracked.raised {
                set_topmost(window, false)?;
                tracked.raised = false;
            }
            if !minimized {
                unmaximize(window);
                park(window, self.screen)?;
            }
            return Ok(());
        }

        let restored = unmaximize(window);
        self.place(
            window,
            &mut tracked.motion,
            from_visible_frame(window, placement.rect),
            animate && !restored,
        )?;
        if !tracked.raised && !tracked.original.topmost {
            set_topmost(window, true)?;
            tracked.raised = true;
        }
        Ok(())
    }

    fn apply_floating(
        &self,
        window: HWND,
        tracked: &mut Tracked,
        placement: Placement,
        scratchpad: bool,
        animate: bool,
    ) -> windows::core::Result<()> {
        let entering = tracked.floating.is_none();
        let restored = (entering || !placement.visible) && unmaximize(window);
        let mut floating = tracked.floating.take().unwrap_or_else(|| {
            let rect = window_rect(window).unwrap_or(tracked.original.rect);
            Floating::new(entering_float_rect(
                tracked.last_float_rect,
                rect,
                placement.rect,
                scratchpad,
            ))
        });

        if !floating.parked && !entering && !tracked.motion.is_active() {
            floating.rect = window_rect(window).unwrap_or(floating.rect);
        }
        let result = if !placement.visible {
            park(window, self.screen).map(|()| floating.parked = true)
        } else {
            let area_changed = floating.last_area != Some(placement.rect);
            let fit = area_changed && !contains_center(placement.rect, floating.rect);
            let result = if entering || floating.parked || fit {
                let target = if scratchpad && (entering || floating.parked || area_changed) {
                    centered_float(floating.rect, placement.rect)
                } else if fit {
                    fit_on_screen(floating.rect, placement.rect)
                } else {
                    floating.rect
                };
                self.place(window, &mut tracked.motion, target, animate && !restored)
                    .map(|()| {
                        floating.rect = if tracked.motion.is_active() {
                            target
                        } else {
                            window_rect(window).unwrap_or(target)
                        };
                    })
            } else {
                Ok(())
            };
            result.map(|()| {
                floating.parked = false;
                floating.last_area = Some(placement.rect);
            })
        };
        if !entering || result.is_ok() {
            tracked.floating = Some(floating);
        }
        result
    }
}

pub(super) fn animation_duration(config: &Config) -> Duration {
    if !config.animations.enabled || config.animations.duration_ms == 0 {
        return Duration::ZERO;
    }
    let mut enabled = BOOL(0);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into the supplied buffer.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if result.is_ok() && enabled.as_bool() {
        Duration::from_secs_f64(
            f64::from(config.animations.duration_ms)
                / (1000.0 * f64::from(config.animations.speed)),
        )
    } else {
        Duration::ZERO
    }
}

pub(super) fn cancel_animation(id: WindowId) {
    ORIGINALS.with(|entries| {
        if let Some(tracked) = entries.borrow_mut().get_mut(&id) {
            tracked.motion.update_visibility(false, false);
        }
    });
}

pub(super) fn animations_active() -> bool {
    ORIGINALS.with(|entries| {
        entries
            .borrow()
            .values()
            .any(|tracked| tracked.motion.is_active())
    })
}

pub(super) fn animate_frame(now: Instant, finish: bool) {
    let moves = ORIGINALS.with(|entries| {
        entries
            .borrow_mut()
            .iter_mut()
            .filter_map(|(&id, tracked)| {
                if !tracked.motion.is_active() {
                    return None;
                }
                let window = hwnd(id);
                let mut pid = 0;
                // SAFETY: Win32 validates the handle and writes at most one PID into a live buffer.
                let eligible = unsafe {
                    GetWindowThreadProcessId(window, Some(&mut pid)) != 0
                        && pid == tracked.original.pid
                        && IsWindowVisible(window).as_bool()
                        && !IsIconic(window).as_bool()
                        && !IsZoomed(window).as_bool()
                };
                if !eligible {
                    tracked.motion.update_visibility(false, false);
                    return None;
                }
                let rect = if finish {
                    tracked.motion.finish()
                } else {
                    tracked.motion.frame(now)
                }?;
                Some((window, rect))
            })
            .collect::<Vec<_>>()
    });
    if super::events::ending_session() || moves.is_empty() || defer_moves(&moves).is_ok() {
        return;
    }
    for (window, rect) in moves {
        if super::events::ending_session() {
            break;
        }
        if let Err(error) = set_window_rect(window, rect, ANIMATION_FLAGS) {
            log::debug!("could not animate a managed window: {error}");
        }
    }
}

const ANIMATION_FLAGS: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_NOZORDER.0 | SWP_NOCOPYBITS.0);

fn defer_moves(moves: &[(HWND, Rect)]) -> windows::core::Result<()> {
    // SAFETY: this thread owns the batch. Each successful DeferWindowPos returns the
    // updated handle; a failed call discards the batch. No borrowed data crosses the calls.
    unsafe {
        let mut batch = BeginDeferWindowPos(moves.len().min(i32::MAX as usize) as i32)?;
        for &(window, rect) in moves {
            batch = DeferWindowPos(
                batch,
                window,
                None,
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                ANIMATION_FLAGS,
            )?;
        }
        EndDeferWindowPos(batch)
    }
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

fn unmaximize(window: HWND) -> bool {
    // SAFETY: these calls operate on a managed HWND and borrow no Windows memory.
    unsafe {
        let zoomed = IsZoomed(window).as_bool();
        if zoomed {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
        zoomed
    }
}

fn park(window: HWND, screen: Rect) -> windows::core::Result<()> {
    let (x, y) = parking_position(screen);
    move_window(window, Rect::new(x, y, 0, 0), true)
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
    set_window_rect(window, target, flags)
}

fn set_window_rect(
    window: HWND,
    target: Rect,
    flags: SET_WINDOW_POS_FLAGS,
) -> windows::core::Result<()> {
    set_window_rect_with_order(window, None, target, flags)
}

fn set_window_rect_with_order(
    window: HWND,
    order: Option<HWND>,
    target: Rect,
    flags: SET_WINDOW_POS_FLAGS,
) -> windows::core::Result<()> {
    // SAFETY: SetWindowPos validates both handles; flags control activation and reordering.
    unsafe { SetWindowPos(window, order, target.x, target.y, target.w, target.h, flags) }
}

pub(super) fn close(id: WindowId) {
    // SAFETY: WM_CLOSE has no payload pointers; stale window handles are rejected.
    if let Err(error) = unsafe { PostMessageW(Some(hwnd(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
        log::warn!("could not close a managed window: {error}");
    }
}

pub(super) fn border(id: WindowId, color: u32) {
    let window = hwnd(id);
    if window_process::is_own(window) {
        return;
    }
    // SAFETY: DWM reads one DWORD; unsupported Windows versions can reject the attribute.
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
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
