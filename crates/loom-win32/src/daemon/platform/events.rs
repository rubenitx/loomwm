use std::{
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    sync::atomic::{AtomicU32, Ordering},
};

use loom_core::WindowId;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        Console::{
            CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT,
            CTRL_SHUTDOWN_EVENT, SetConsoleCtrlHandler,
        },
        LibraryLoader::GetModuleHandleW,
    },
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::*,
    },
};
use windows::core::{BOOL, w};

use super::{focus, os_error, windows as managed_windows};
use crate::Result;
use crate::daemon::decisions::{RingMotion, is_window_event};

pub(super) const WAKE_EVENTS: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Event {
    Display,
    /// Explorer recreated the taskbar; its styling must be applied again.
    Taskbar,
    Inspect(WindowId),
    Title(WindowId),
    Destroy(WindowId),
    Minimize(WindowId),
    Foreground(WindowId, u32),
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static RING_MOTION: RefCell<RingMotion> = RefCell::default();
    static ENDING_SESSION: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn take(batch: &mut VecDeque<Event>) {
    EVENTS.with(|events| std::mem::swap(batch, &mut *events.borrow_mut()));
}

pub(super) fn ending_session() -> bool {
    ENDING_SESSION.get()
}

fn enqueue(event: Event) {
    EVENTS.with(|events| {
        let mut events = events.borrow_mut();
        if events.back() == Some(&event) {
            return;
        }
        if events.is_empty() {
            // SAFETY: this callback runs on the WM thread, which already has a message queue.
            let _ = unsafe {
                PostThreadMessageW(
                    ::windows::Win32::System::Threading::GetCurrentThreadId(),
                    WAKE_EVENTS,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
        events.push_back(event);
    });
}

#[derive(Default)]
pub(super) struct RingHook {
    hook: Option<HWINEVENTHOOK>,
    thread: u32,
    warned_threads: HashSet<u32>,
}

impl RingHook {
    pub fn track(&mut self, target: Option<WindowId>) {
        RING_MOTION.with_borrow_mut(|motion| motion.track(target));
        // SAFETY: querying the tracked HWND doesn't dereference it; invalid windows return zero.
        let thread = target.map_or(0, |id| unsafe {
            GetWindowThreadProcessId(managed_windows::hwnd(id), None)
        });
        if self.thread == thread && (thread == 0 || self.hook.is_some()) {
            return;
        }
        self.thread = thread;
        if let Some(hook) = self.hook.take() {
            // SAFETY: this thread installed the hook.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        if thread != 0 {
            // SAFETY: out-of-context events are dispatched on this thread.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(on_ring_location),
                    0,
                    thread,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.is_invalid() {
                self.hook = Some(hook);
            } else if self.warned_threads.insert(thread) {
                log::warn!(
                    "could not hook window moves on thread {thread}; will retry on the next track call"
                );
            }
        }
    }
}

impl Drop for RingHook {
    fn drop(&mut self) {
        self.track(None);
    }
}

pub(super) fn ring_pending() -> bool {
    RING_MOTION.with_borrow(RingMotion::pending)
}

pub(super) fn ring_frame() {
    RING_MOTION.with_borrow_mut(RingMotion::frame);
}

unsafe extern "system" fn on_ring_location(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if !is_window_event(!hwnd.is_invalid(), object, child) {
        return;
    }
    let id = managed_windows::id(hwnd);
    if !RING_MOTION.with_borrow(|motion| motion.accepts(id)) {
        return;
    }
    // SAFETY: these functions read the current foreground HWND and wake this thread's queue.
    unsafe {
        if hwnd == GetForegroundWindow()
            && RING_MOTION.with_borrow_mut(|motion| motion.claim_wake(id))
        {
            let _ = PostThreadMessageW(
                ::windows::Win32::System::Threading::GetCurrentThreadId(),
                WAKE_EVENTS,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub(super) struct Hooks(Vec<HWINEVENTHOOK>);

impl Hooks {
    pub fn install() -> Result<Self> {
        let mut hooks = Self(Vec::new());
        for (first, last) in [
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        ] {
            // SAFETY: the callback is static and out-of-context events are dispatched on this thread.
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(on_event),
                    0,
                    0,
                    // Track foreground changes to our own windows too, but do not manage them.
                    WINEVENT_OUTOFCONTEXT
                        | if first == EVENT_SYSTEM_FOREGROUND {
                            0
                        } else {
                            WINEVENT_SKIPOWNPROCESS
                        },
                )
            };
            if hook.is_invalid() {
                return Err(os_error(format!(
                    "could not install WinEvent hook {first:#x}–{last:#x}"
                )));
            }
            hooks.0.push(hook);
        }
        Ok(hooks)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in self.0.drain(..) {
            // SAFETY: each hook was installed by the current thread and is unhooked once.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    event_tick: u32,
) {
    if !is_window_event(!hwnd.is_invalid(), object, child) {
        return;
    }
    let id = managed_windows::id(hwnd);
    enqueue(match event {
        EVENT_SYSTEM_FOREGROUND => {
            // loomwm's own panels (overview, switcher, palette) hand focus back right after
            // closing; treating them as foreign would make the guard deny that hand-off.
            let own = crate::window_process::is_own(hwnd);
            focus::record(id, event_tick, own || managed_windows::tracked(id));
            Event::Foreground(id, event_tick)
        }
        EVENT_OBJECT_DESTROY => Event::Destroy(id),
        EVENT_OBJECT_NAMECHANGE => Event::Title(id),
        EVENT_SYSTEM_MINIMIZESTART => Event::Minimize(id),
        _ => Event::Inspect(id),
    });
}

pub(super) struct NotificationWindow(HWND);

impl NotificationWindow {
    pub fn create() -> Result<Self> {
        let class = w!("LoomwmDaemonNotifications");
        // SAFETY: the class uses a static name and window procedure; the resulting HWND is owned here.
        unsafe {
            let instance = GetModuleHandleW(None)
                .map_err(|error| os_error(error.to_string()))?
                .into();
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&window_class) == 0 {
                let error = ::windows::core::Error::from_thread();
                if error.code()
                    != ::windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS.to_hresult()
                {
                    return Err(os_error(error.to_string()));
                }
            }
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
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
            )
            .map(Self)
            .map_err(|error| os_error(error.to_string()))
        }
    }
}

impl Drop for NotificationWindow {
    fn drop(&mut self) {
        // SAFETY: the callback window was created by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            enqueue(Event::Display);
            LRESULT(0)
        }
        _ if msg == super::taskbar::taskbar_created_message() => {
            enqueue(Event::Taskbar);
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wp.0 != 0 {
                ENDING_SESSION.set(true);
                managed_windows::restore_all();
                // SAFETY: this notification window belongs to the WM thread.
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: the window procedure runs on the WM thread.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: pass the unmodified unhandled message to Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

static CONSOLE_THREAD: AtomicU32 = AtomicU32::new(0);

pub(super) struct ConsoleHandler;

impl ConsoleHandler {
    pub fn install(thread: u32) -> Result<Self> {
        CONSOLE_THREAD.store(thread, Ordering::Release);
        // SAFETY: the callback is static and accesses only the atomic thread ID.
        if let Err(error) = unsafe { SetConsoleCtrlHandler(Some(console_handler), true) } {
            CONSOLE_THREAD.store(0, Ordering::Release);
            return Err(os_error(error.to_string()));
        }
        Ok(Self)
    }
}

impl Drop for ConsoleHandler {
    fn drop(&mut self) {
        CONSOLE_THREAD.store(0, Ordering::Release);
        // SAFETY: unregister the same static callback that was installed.
        let _ = unsafe { SetConsoleCtrlHandler(Some(console_handler), false) };
    }
}

unsafe extern "system" fn console_handler(event: u32) -> BOOL {
    let thread = CONSOLE_THREAD.load(Ordering::Acquire);
    if thread == 0 {
        return false.into();
    }
    match event {
        CTRL_C_EVENT | CTRL_BREAK_EVENT => {
            // SAFETY: the ID identifies the WM thread with its preinitialized queue.
            unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }
                .is_ok()
                .into()
        }
        // Windows kills the process as soon as this handler returns, so wait
        // (bounded by the system's ~5 s grace period) for the restore to finish.
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT => {
            // SAFETY: as above.
            let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(4500);
            while !managed_windows::RESTORED.load(Ordering::Acquire)
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            true.into()
        }
        _ => false.into(),
    }
}
