//! Low-level keyboard and mouse hooks on a dedicated thread.
//!
//! The callbacks must return well within the system's `LowLevelHooksTimeout`, so they only
//! consult the precomputed tables in [`Engine`] and hand every command to the WM thread.
//! Events injected by this module carry [`MARKER`] in `dwExtraInfo`, which the hooks skip.

use std::{
    cell::Cell,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, Mutex, MutexGuard, Once, PoisonError, TryLockError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use ::windows::Win32::{
    Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        SystemInformation::GetTickCount,
        Threading::{
            GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS,
            KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
            MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT, MapVirtualKeyW, SendInput,
            VIRTUAL_KEY,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT,
            KillTimer, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
            SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
            WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
            WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
            WM_SYSKEYUP, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP,
        },
    },
};
use loom_config::{Config, MouseButton};
use loom_core::Command;

use super::{
    super::input::{Axis, Engine, InjectedKeys, MouseResult, Target},
    os_error,
    threads::join_until,
};
use crate::Result;

/// Tags the events this module injects ("LOOM").
const MARKER: usize = 0x4c4f_4f4d;
const REAPPLY: u32 = WM_APP + 1;

type Post = Arc<dyn Fn(Command) + Send + Sync>;

struct Shared {
    engine: Engine,
    pending: Option<Engine>,
    capture: Option<bool>,
    post: Post,
}

/// The hook callbacks have no context pointer, so the one input layer lives in a static.
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static INJECTED: Mutex<InjectedKeys> = Mutex::new(InjectedKeys::new());
static STOPPING: AtomicBool = AtomicBool::new(false);
/// Incremented per started layer, so a late-exiting old hook thread cannot touch a newer layer.
static GENERATION: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // Routing and the engines are swapped on the hook thread, between callbacks.
    static TRACKED_KEYS: std::cell::RefCell<[bool; 256]> = const { std::cell::RefCell::new([false; 256]) };
    static WHEEL: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    static MOUSE_REMAPS: Cell<bool> = const { Cell::new(false) };
    static TAP_PENDING: Cell<bool> = const { Cell::new(false) };
    static HOLD_TIMER: Cell<usize> = const { Cell::new(0) };
    static HOLD_PENDING: Cell<bool> = const { Cell::new(false) };
    static HOLD_TIMER_WARNING: Once = const { Once::new() };
}

fn shared() -> MutexGuard<'static, Option<Shared>> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Owns the hook thread; dropping it unhooks and releases every held remapped key.
pub(super) struct InputLayer {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    stop_posted: bool,
}

impl InputLayer {
    pub fn start(config: &Config, post: impl Fn(Command) + Send + Sync + 'static) -> Result<Self> {
        install_panic_release();
        let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
        STOPPING.store(false, Ordering::Release);
        *shared() = Some(Shared {
            engine: Engine::new(config),
            pending: None,
            capture: None,
            post: Arc::new(post),
        });
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("loomwm-input".into())
            .spawn(move || run(&ready, generation))
            .map_err(|error| os_error(error.to_string()))?;
        match started.recv() {
            Ok(thread_id) => Ok(Self {
                thread_id,
                thread: Some(thread),
                stop_posted: false,
            }),
            Err(_) => {
                let _ = thread.join();
                *shared() = None;
                Err(os_error("input thread exited during startup"))
            }
        }
    }

    /// Swap routing tables on the hook thread, keeping each already-pressed key's route.
    pub fn reconfigure(&self, config: &Config) {
        let engine = Engine::new(config);
        if let Some(shared) = shared().as_mut() {
            shared.pending = Some(engine);
        }
        self.wake();
    }

    pub fn set_capture(&self, capture: bool) {
        if let Some(shared) = shared().as_mut() {
            shared.capture = Some(capture);
        }
        self.wake();
    }

    fn wake(&self) {
        queue_reapply(self.thread_id);
    }

    /// Wake the hook thread before restoration or any joins on the daemon thread.
    pub fn request_stop(&mut self) {
        let Some(thread) = &self.thread else { return };
        if self.stop_posted || thread.is_finished() {
            return;
        }
        // Stop dispatching input and queued reconfigurations while WM_QUIT is in flight.
        STOPPING.store(true, Ordering::Release);
        // SAFETY: `run` returns its own thread ID only after creating its message queue.
        match unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) } {
            Ok(()) => self.stop_posted = true,
            Err(error) if !thread.is_finished() => {
                log::warn!("could not stop the input hook thread: {error}");
            }
            Err(_) => {}
        }
    }
}

fn queue_reapply(thread: u32) {
    // SAFETY: the hook thread creates its queue before routing any input.
    if let Err(error) = unsafe { PostThreadMessageW(thread, REAPPLY, WPARAM(0), LPARAM(0)) } {
        log::warn!("could not update the input hooks: {error}");
    }
}

impl Drop for InputLayer {
    fn drop(&mut self) {
        self.request_stop();
        if let Some(thread) = self.thread.take() {
            super::shutdown_phase("input hook join and key release", || {
                join_until(
                    thread,
                    Instant::now() + Duration::from_millis(250),
                    "input hook",
                );
                // Fallback if the hook thread failed to reach its normal release path.
                release_held_after_panic();
            });
        }
    }
}

fn run(ready: &mpsc::Sender<u32>, generation: u64) {
    let mut message = MSG::default();
    // SAFETY: PeekMessageW creates this thread's queue and writes at most one message.
    let thread_id = unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        GetCurrentThreadId()
    };
    let mut hooks = Hooks::default();
    hooks.sync();
    if ready.send(thread_id).is_err() {
        return;
    }
    while !STOPPING.load(Ordering::Acquire) {
        // SAFETY: the buffer receives one message and is only read after GetMessageW succeeds.
        let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if status <= 0 || message.message == WM_QUIT || STOPPING.load(Ordering::Acquire) {
            break;
        }
        if message.message == REAPPLY && message.hwnd.is_invalid() {
            hooks.sync();
        } else if message.message == WM_TIMER
            && HOLD_TIMER.get() != 0
            && message.wParam.0 == HOLD_TIMER.get()
        {
            hold_timeout();
        } else {
            // SAFETY: the message came from this thread's queue.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    set_hold_pending(false);
    // Sending key-ups from another thread can wait for this thread to pump messages.
    if GENERATION.load(Ordering::Acquire) == generation {
        STOPPING.store(true, Ordering::Release);
        release_held(shared());
    }
    drop(hooks);
}

/// The installed hooks; they exist only while the configuration needs them.
#[derive(Default)]
struct Hooks {
    keyboard: Option<HHOOK>,
    mouse: Option<HHOOK>,
}

impl Hooks {
    fn sync(&mut self) {
        let (keyboard, mouse, released, hold) = {
            let mut guard = shared();
            let Some(shared) = guard.as_mut() else { return };
            if let Some(engine) = shared.pending.take() {
                shared.engine.replace(engine);
            }
            let capture = shared.capture.take();
            if let Some(capture) = capture {
                shared.engine.set_capture(capture);
            }
            let hold = sync_hold_timer(&mut shared.engine);
            TRACKED_KEYS.with(|keys| {
                *keys.borrow_mut() = std::array::from_fn(|vk| shared.engine.tracks_key(vk as u8));
            });
            WHEEL.set([
                shared.engine.inverts(Axis::Vertical),
                shared.engine.inverts(Axis::Horizontal),
            ]);
            TAP_PENDING.set(shared.engine.tap_pending());
            MOUSE_REMAPS.set(shared.engine.wants_mouse_remaps());
            (
                shared.engine.wants_keyboard(),
                shared.engine.wants_mouse(),
                capture.is_some(),
                hold,
            )
        };
        if released {
            release_injected();
        }
        if let Some(target) = hold {
            send_key(target, true);
        }
        Self::set(&mut self.keyboard, keyboard, WH_KEYBOARD_LL, keyboard_proc);
        Self::set(&mut self.mouse, mouse, WH_MOUSE_LL, mouse_proc);
    }

    fn set(
        slot: &mut Option<HHOOK>,
        wanted: bool,
        kind: ::windows::Win32::UI::WindowsAndMessaging::WINDOWS_HOOK_ID,
        proc: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
    ) {
        match (wanted, slot.is_some()) {
            (true, false) => {
                // SAFETY: the callback is a static function; a low-level hook runs on this
                // thread, which pumps messages in `run`.
                let installed = unsafe {
                    let module = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).ok();
                    SetWindowsHookExW(kind, Some(proc), module, 0)
                };
                match installed {
                    Ok(hook) => *slot = Some(hook),
                    Err(error) => log::warn!("could not install input hook {}: {error}", kind.0),
                }
            }
            (false, true) => {
                if let Some(hook) = slot.take() {
                    // SAFETY: the hook was installed by this thread and is removed once.
                    let _ = unsafe { UnhookWindowsHookEx(hook) };
                }
            }
            _ => {}
        }
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in [self.keyboard.take(), self.mouse.take()]
            .into_iter()
            .flatten()
        {
            // SAFETY: each hook was installed by this thread and is removed once.
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    }
}

/// A panic may have happened while a callback held the lock, so never wait for it.
fn release_held_after_panic() {
    let guard = match SHARED.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            release_injected();
            return;
        }
    };
    release_held(guard);
}

fn release_held(mut guard: MutexGuard<'_, Option<Shared>>) {
    if let Some(shared) = guard.as_mut() {
        shared.engine.release_all();
    }
    drop(guard);
    release_injected();
}

/// A panic anywhere in the process must not leave a remapped modifier stuck down.
fn install_panic_release() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            release_held_after_panic();
            previous(info);
        }));
    });
}

fn set_hold_pending(pending: bool) {
    HOLD_PENDING.set(pending);
    match (pending, HOLD_TIMER.get()) {
        (true, 0) => {
            // SAFETY: this is the hook thread, which receives the timer messages.
            HOLD_TIMER.set(unsafe { SetTimer(None, 0, 15, None) });
        }
        (false, timer) if timer != 0 => {
            // SAFETY: the timer belongs to this thread and is only killed once.
            let _ = unsafe { KillTimer(None, timer) };
            HOLD_TIMER.set(0);
        }
        _ => {}
    }
}

fn sync_hold_timer(engine: &mut Engine) -> Option<Target> {
    set_hold_pending(engine.hold_pending());
    if HOLD_PENDING.get() && HOLD_TIMER.get() == 0 {
        HOLD_TIMER_WARNING.with(|warning| {
            warning.call_once(|| {
                log::warn!("could not start the dual-role key timer; committing holds immediately");
            })
        });
        let target = engine.commit_hold();
        set_hold_pending(false);
        target
    } else {
        None
    }
}

fn hold_timeout() {
    let target = {
        let mut guard = shared();
        let Some(shared) = guard.as_mut() else { return };
        // SAFETY: GetTickCount takes no arguments and shares the hook event time base.
        let target = shared.engine.hold_timeout(unsafe { GetTickCount() });
        set_hold_pending(shared.engine.hold_pending());
        target
    };
    if let Some(target) = target {
        send_key(target, true);
    }
}

fn release_injected() {
    // Do not hold a lock across SendInput: it may re-enter a low-level hook.
    let targets: Vec<_> = INJECTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .held()
        .collect();
    for target in targets {
        send_key(target, false);
    }
}

fn input_of(mi: MOUSEINPUT) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi },
    }
}

fn send(inputs: &[INPUT]) -> usize {
    // SAFETY: `inputs` is a valid slice of fully initialised INPUT structures.
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) as usize }
}

fn send_tracked(inputs: &[INPUT], has_down: bool) {
    if has_down && STOPPING.load(Ordering::Acquire) {
        return;
    }
    let sent = send(inputs);
    let mut injected = INJECTED.lock().unwrap_or_else(PoisonError::into_inner);
    for input in &inputs[..sent] {
        debug_assert_eq!(input.r#type, INPUT_KEYBOARD);
        // SAFETY: all inputs passed here came from key_input and use the keyboard arm.
        let key = unsafe { input.Anonymous.ki };
        injected.sent(
            Target {
                vk: key.wVk.0 as u8,
                extended: key.dwFlags.contains(KEYEVENTF_EXTENDEDKEY),
            },
            !key.dwFlags.contains(KEYEVENTF_KEYUP),
        );
    }
    drop(injected);
    if sent != inputs.len() {
        log::debug!("keyboard SendInput accepted {sent}/{} events", inputs.len());
    }
}

fn send_key(target: Target, down: bool) {
    send_tracked(&[key_input(target, down)], down);
}

fn key_input(target: Target, down: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    if target.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    // SAFETY: MapVirtualKeyW only reads its arguments.
    let scan = unsafe { MapVirtualKeyW(u32::from(target.vk), MAPVK_VK_TO_VSC) };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(u16::from(target.vk)),
                wScan: scan as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MARKER,
            },
        },
    }
}

fn send_mouse_keys(keys: [Option<Target>; 5], hold: Option<Target>) {
    fn pressed(vk: u8) -> bool {
        // SAFETY: this reads the current virtual key state.
        (unsafe { GetAsyncKeyState(i32::from(vk)) }) < 0
    }

    let [ctrl, alt, shift, win, Some(key)] = keys else {
        return;
    };
    if hold == Some(key) || pressed(key.vk) {
        return;
    }
    let [ctrl, alt, shift, win] = [ctrl, alt, shift, win].map(|target| {
        target.filter(|key| {
            let right = key.vk + 1;
            !hold.is_some_and(|hold| hold.vk == key.vk || hold.vk == right)
                && !pressed(key.vk)
                && !pressed(right)
        })
    });
    let mut inputs = [INPUT::default(); 10];
    let mut count = 0;
    for (targets, down) in [
        ([ctrl, alt, shift, win, Some(key)], true),
        ([Some(key), win, shift, alt, ctrl], false),
    ] {
        for target in targets.into_iter().flatten() {
            inputs[count] = key_input(target, down);
            count += 1;
        }
    }
    send_tracked(&inputs[..count], true);
}

fn send_wheel(axis: Axis, delta: i32) {
    send(&[input_of(MOUSEINPUT {
        dx: 0,
        dy: 0,
        // The wheel delta is a signed value carried in an unsigned field.
        mouseData: delta as u32,
        dwFlags: match axis {
            Axis::Vertical => MOUSEEVENTF_WHEEL,
            Axis::Horizontal => MOUSEEVENTF_HWHEEL,
        },
        time: 0,
        dwExtraInfo: MARKER,
    })]);
}

/// A panic must never unwind into the OS. Report why an event passes through.
fn guarded(handler: impl FnOnce() -> bool, on_pass: impl FnOnce(&str, bool)) -> bool {
    let (reason, emergency) = if STOPPING.load(Ordering::Acquire) {
        ("stopping", true)
    } else {
        match panic::catch_unwind(AssertUnwindSafe(handler)) {
            Ok(true) => return true,
            Ok(false) => ("not swallowed", false),
            Err(_) => ("handler panicked", true),
        }
    };
    on_pass(reason, emergency);
    false
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to a KBDLLHOOKSTRUCT valid during this call.
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = match wparam.0 as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
            WM_KEYUP | WM_SYSKEYUP => Some(false),
            _ => None,
        };
        if let Some(down) = down
            && event.dwExtraInfo != MARKER
            && matches!(event.vkCode, 0x14 | 0x5b | 0x5c)
        {
            log::debug!(
                "Caps/Win input: vk={:#x}, scan={:#x}, flags={:#x}, down={down}",
                event.vkCode,
                event.scanCode,
                event.flags.0
            );
        }
        if let Some(down) = down
            && event.dwExtraInfo != MARKER
            && (HOLD_PENDING.get()
                || TAP_PENDING.get()
                || event.vkCode < 256
                    && TRACKED_KEYS.with(|keys| keys.borrow()[event.vkCode as usize]))
            && guarded(
                || on_key(event, down),
                |reason, emergency| {
                    let guard = shared();
                    let replaced = guard
                        .as_ref()
                        .is_some_and(|shared| shared.engine.replaced_key(event.vkCode));
                    log::debug!(
                        "keyboard hook pass-through: vk={:#x}, down={down}, reason={reason}, replaced={replaced}",
                        event.vkCode
                    );
                    if emergency || replaced {
                        release_held(guard);
                        set_hold_pending(false);
                    }
                },
            )
        {
            return LRESULT(1);
        }
    }
    // SAFETY: forwards the unmodified arguments of this callback.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Returns whether the physical event is swallowed.
fn on_key(event: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let (result, post, hold, unhook) = {
        let mut guard = shared();
        let Some(shared) = guard.as_mut() else {
            return false;
        };
        let result = shared.engine.key(event.vkCode, down, event.time);
        let hold = sync_hold_timer(&mut shared.engine);
        TAP_PENDING.set(shared.engine.tap_pending());
        let post = result.trigger.is_some().then(|| Arc::clone(&shared.post));
        let unhook = !down && !shared.engine.wants_keyboard();
        (result, post, hold, unhook)
    };
    if unhook {
        // SAFETY: this callback runs on the input thread.
        queue_reapply(unsafe { GetCurrentThreadId() });
    }
    // The lock is released first: injecting can re-enter this hook.
    if let Some(target) = result.before {
        send_key(target, true);
    }
    if let Some(target) = hold {
        send_key(target, true);
    }
    if let Some(target) = result.pulse {
        send_tracked(&[key_input(target, true), key_input(target, false)], true);
    }
    if let (Some(command), Some(post)) = (result.trigger, post) {
        post(command);
    }
    if let Some(target) = result.replace {
        if matches!(event.vkCode, 0x14 | 0x5b | 0x5c) {
            log::debug!(
                "input remap: vk={:#x} -> {:#x}, down={down}",
                event.vkCode,
                target.vk
            );
        }
        send_key(target, down);
        true
    } else if result.suppressed {
        true
    } else if result.before.is_some() {
        // Preserve the hardware scan code and put the companion behind the injected hold.
        let flags = if event.flags.0 & 1 != 0 {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        send(&[INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(event.vkCode as u16),
                    wScan: event.scanCode as u16,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: MARKER,
                },
            },
        }]);
        true
    } else {
        false
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let pending = TAP_PENDING.get() || HOLD_PENDING.get();
        let remaps = MOUSE_REMAPS.get();
        let message = wparam.0 as u32;
        let route = match message {
            WM_MOUSEWHEEL if WHEEL.get()[0] || pending => Some(Some(Axis::Vertical)),
            WM_MOUSEHWHEEL if WHEEL.get()[1] || pending || remaps => Some(Some(Axis::Horizontal)),
            WM_LBUTTONDOWN | WM_RBUTTONDOWN if pending => Some(None),
            WM_MBUTTONDOWN | WM_XBUTTONDOWN if pending || remaps => Some(None),
            WM_MBUTTONUP | WM_XBUTTONUP if remaps => Some(None),
            _ => None,
        };
        if let Some(axis) = route {
            // SAFETY: for HC_ACTION, lparam points to an MSLLHOOKSTRUCT valid during this call.
            let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            if event.dwExtraInfo != MARKER
                && guarded(
                    || on_mouse(axis, message, event),
                    |reason, emergency| {
                        log::debug!(
                            "mouse hook pass-through: message={message:#x}, reason={reason}"
                        );
                        if emergency {
                            release_held(shared());
                            set_hold_pending(false);
                        }
                    },
                )
            {
                return LRESULT(1);
            }
        }
    }
    // SAFETY: forwards the unmodified arguments of this callback.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn mouse_button(message: u32, data: u32) -> Option<MouseButton> {
    let high = (data >> 16) as i16;
    match (message, high) {
        (WM_MBUTTONDOWN | WM_MBUTTONUP, _) => Some(MouseButton::Middle),
        (WM_XBUTTONDOWN | WM_XBUTTONUP, 1) => Some(MouseButton::X1),
        (WM_XBUTTONDOWN | WM_XBUTTONUP, 2) => Some(MouseButton::X2),
        (WM_MOUSEHWHEEL, 1..) => Some(MouseButton::TiltRight),
        (WM_MOUSEHWHEEL, ..=-1) => Some(MouseButton::TiltLeft),
        _ => None,
    }
}

/// Returns whether the physical event is swallowed.
fn on_mouse(axis: Option<Axis>, message: u32, event: &MSLLHOOKSTRUCT) -> bool {
    let up = matches!(message, WM_MBUTTONUP | WM_XBUTTONUP);
    let (result, inverted, hold, post) = {
        let mut guard = shared();
        let Some(shared) = guard.as_mut() else {
            return false;
        };
        let engine = &mut shared.engine;
        let result = mouse_button(message, event.mouseData)
            .map_or(MouseResult::Pass, |button| engine.mouse_remap(button, !up));
        let hold = (!up).then(|| engine.commit_hold()).flatten();
        set_hold_pending(engine.hold_pending());
        let inverted = match axis {
            Some(axis) if result == MouseResult::Pass => engine
                .wheel(axis, event.mouseData, event.time)
                .map(|delta| (axis, delta)),
            _ => {
                if !up {
                    engine.mouse_button(event.time);
                }
                None
            }
        };
        TAP_PENDING.set(engine.tap_pending());
        MOUSE_REMAPS.set(engine.wants_mouse_remaps());
        let post = matches!(result, MouseResult::Command(_)).then(|| Arc::clone(&shared.post));
        (result, inverted, hold, post)
    };
    if let Some(target) = hold {
        send_key(target, true);
    }
    match (result, inverted) {
        (MouseResult::Keys(keys), _) => send_mouse_keys(keys, hold),
        (MouseResult::Command(command), _) => {
            if let Some(post) = post {
                post(command);
            }
        }
        (MouseResult::Swallow, _) => {}
        (MouseResult::Pass, Some((axis, delta))) => send_wheel(axis, delta),
        (MouseResult::Pass, None) => return false,
    }
    true
}

#[cfg(test)]
#[test]
fn quit_wakes_and_stops_the_input_thread() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::Threading::WaitForSingleObject,
    };

    // Use the real Windows message queue without installing global hooks on the test machine.
    let mut layer = InputLayer::start(&Config::default(), |_| {}).unwrap();
    layer.request_stop();
    let thread = layer.thread.as_ref().unwrap();
    // SAFETY: the join handle keeps the Windows thread handle live throughout this wait.
    let result = unsafe { WaitForSingleObject(HANDLE(thread.as_raw_handle()), 1_000) };
    assert_eq!(result, WAIT_OBJECT_0);
    layer.thread.take().unwrap().join().unwrap();
    assert!(
        !guarded(
            || true,
            |reason, emergency| {
                assert_eq!(reason, "stopping");
                assert!(emergency);
            }
        ),
        "a stopped hook must not process input"
    );
    STOPPING.store(false, Ordering::Release);
}
