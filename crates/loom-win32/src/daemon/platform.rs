mod border;
mod dim;
mod events;
pub(crate) mod focus;
mod hotkeys;
mod input;
mod monitors;
mod pipe;
mod taskbar;
mod threads;
mod windows;

use std::{
    collections::{HashMap, VecDeque},
    os::windows::process::CommandExt,
    path::PathBuf,
    process,
    sync::{
        Arc, Mutex,
        atomic::AtomicBool,
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use ::windows::Win32::{
    Foundation::{
        CloseHandle, HANDLE, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
    },
    System::{
        SystemInformation::GetTickCount,
        Threading::{CreateMutexW, GetCurrentThreadId, ReleaseMutex, WaitForSingleObject},
    },
    UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, KillTimer, MSG, PM_NOREMOVE, PeekMessageW,
        PostThreadMessageW, SetTimer, TranslateMessage, WM_APP, WM_HOTKEY, WM_TIMER,
    },
};
use ::windows::core::w;
use loom_config::{Binding, Config, RuleMatch};
use loom_core::{
    Command, FloatingMode, MonitorId, MonitorInfo, Step, WindowId, World,
    bar::{layout_work_area, top_bar_rect},
};
use loom_insights::{Focus, Insights};

use super::{
    Update, WindowMeta,
    capture::{CAPTURE_TIMEOUT, end_reason, start_lease},
    decisions::{
        Adoption, FocusHistory, FocusRequests, QuakeLaunch, border_color, dim_target,
        window_adoption,
    },
    shutdown::Completion,
};
use crate::{Error, Result};
use events::{Event, WAKE_EVENTS};
pub(crate) use pipe::settings_reply;

const WAKE_REQUESTS: u32 = WM_APP + 2;

pub(super) enum Request {
    Command(Command),
    InputCommand(Command),
    Focus(WindowId, u32),
    OverlayVisibility(bool),
    AppBarPosition(MonitorId, Option<i32>),
    CaptureKeys(bool),
    CaptureDisconnected,
    IpcCommand(Command, mpsc::Sender<()>),
}

pub(super) struct Handle {
    thread: Option<JoinHandle<Result<()>>>,
    sender: Sender,
    updates: Arc<Mutex<Updates>>,
}

#[derive(Default)]
struct Updates {
    latest: Option<Update>,
    listeners: Vec<Listener>,
    closed: bool,
    quit_started: Completion,
    restoration: Completion,
    finished: Completion,
}

enum Listener {
    Local(mpsc::Sender<Update>),
    Pipe(Arc<mpsc::SyncSender<Update>>),
}

impl Listener {
    fn send(&self, update: &Update) -> bool {
        match self {
            Self::Local(sender) => sender.send(update.clone()).is_ok(),
            Self::Pipe(sender) => sender.try_send(update.clone()).is_ok(),
        }
    }
}

impl Updates {
    fn subscribe(&mut self, listener: Listener) {
        if let Some(update) = &self.latest {
            listener.send(update);
        }
        if !self.closed {
            self.listeners.push(listener);
        }
    }
}

impl Handle {
    pub fn updates(&self) -> Receiver<Update> {
        let (send, receive) = mpsc::channel();
        lock(&self.updates).subscribe(Listener::Local(send));
        receive
    }

    pub fn quit_started(&self) -> Receiver<()> {
        lock(&self.updates).quit_started.subscribe()
    }

    pub fn restoration(&self) -> Receiver<()> {
        lock(&self.updates).restoration.subscribe()
    }

    pub fn shutdown_completion(&self) -> Receiver<()> {
        lock(&self.updates).finished.subscribe()
    }

    pub fn sender(&self) -> Sender {
        self.sender.clone()
    }

    pub fn join(self) -> Result<()> {
        self.join_thread(None)
    }

    pub fn join_timeout(self, timeout: Duration) -> Result<()> {
        self.join_thread(Some(timeout))
    }

    fn join_thread(mut self, timeout: Option<Duration>) -> Result<()> {
        let thread = self
            .thread
            .take()
            .expect("daemon thread is owned by the handle");
        if let Some(timeout) = timeout {
            let result = threads::wait_for_thread(&thread, timeout);
            if result != WAIT_OBJECT_0 {
                let message = format!(
                    "daemon shutdown did not finish in time (wait result {result:?}); exiting anyway"
                );
                log::warn!("{message}");
                return Err(os_error(message));
            }
        }
        thread
            .join()
            .map_err(|_| os_error("window-manager thread panicked"))?
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = self.sender.post(Request::Command(Command::Quit));
            let _ = thread.join();
        }
    }
}

#[derive(Clone)]
pub(super) struct Sender {
    thread_id: u32,
    inbox: Arc<Mutex<Option<VecDeque<Request>>>>,
}

impl Sender {
    pub fn post(&self, request: Request) -> Result<()> {
        let mut inbox = lock(&self.inbox);
        let queue = inbox
            .as_mut()
            .ok_or_else(|| os_error("daemon has stopped"))?;
        if queue.is_empty() {
            // SAFETY: the live inbox is closed before the WM thread exits; it owns the queue.
            unsafe { PostThreadMessageW(self.thread_id, WAKE_REQUESTS, WPARAM(0), LPARAM(0)) }
                .map_err(|error| os_error(error.to_string()))?;
        }
        queue.push_back(request);
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Channels {
    inbox: Arc<Mutex<Option<VecDeque<Request>>>>,
    updates: Arc<Mutex<Updates>>,
    ipc_stopping: Arc<AtomicBool>,
}

impl Channels {
    fn close_updates(&self, restored: bool) {
        let mut updates = lock(&self.updates);
        updates.closed = true;
        if restored {
            // Make restoration observable before the disconnect can trigger GPUI's quit callback.
            updates.restoration.complete();
        }
        updates.listeners.clear();
    }
}

impl Drop for Channels {
    fn drop(&mut self) {
        lock(&self.inbox).take();
        self.close_updates(false);
    }
}

// Runs on the WM thread, before destructors that wait for other threads.
struct RestoreOnExit<'a>(&'a Channels);

fn shutdown_phase(phase: &str, action: impl FnOnce()) {
    let started = Instant::now();
    action();
    log::info!("shutdown: {phase} {} ms", started.elapsed().as_millis());
}

impl Drop for RestoreOnExit<'_> {
    fn drop(&mut self) {
        pipe::stop(&self.0.ipc_stopping);
        lock(&self.0.inbox).take();
        lock(&self.0.updates).quit_started.complete();
        windows::restore_all();
        shutdown_phase("update stream close", || self.0.close_updates(true));
    }
}

struct SignalFinished(Arc<Mutex<Updates>>);

impl Drop for SignalFinished {
    fn drop(&mut self) {
        lock(&self.0).finished.complete();
    }
}

pub(super) fn spawn(
    config: Config,
    reload_path: Option<PathBuf>,
    no_bar: bool,
    insights: Option<Insights>,
) -> Result<Handle> {
    let inbox = Arc::new(Mutex::new(Some(VecDeque::new())));
    let updates = Arc::new(Mutex::new(Updates::default()));
    let channels = Channels {
        inbox: Arc::clone(&inbox),
        updates: Arc::clone(&updates),
        ipc_stopping: Arc::default(),
    };
    let (ready, started) = mpsc::sync_channel(0);

    let finished = Arc::clone(&updates);
    let thread = thread::Builder::new()
        .name("loomwm".into())
        .spawn(move || {
            let _finished = SignalFinished(finished);
            run(config, reload_path, no_bar, insights, channels, ready)
        })
        .map_err(|error| os_error(error.to_string()))?;

    match started.recv() {
        Ok(thread_id) => Ok(Handle {
            thread: Some(thread),
            sender: Sender { thread_id, inbox },
            updates,
        }),
        Err(_) => {
            thread
                .join()
                .map_err(|_| os_error("window-manager thread panicked during startup"))??;
            Err(os_error("window-manager thread exited during startup"))
        }
    }
}

struct Instance(HANDLE);

impl Instance {
    fn acquire() -> Result<Self> {
        // A failed Settings handoff can mean the previous daemon is still tearing down.
        // Take ownership atomically rather than checking the mutex and then racing another start.
        // SAFETY: the mutex name is a static UTF-16 string and the handle is owned by `Self`.
        unsafe {
            let handle = CreateMutexW(None, false, w!("Local\\loomwm-daemon"))
                .map_err(|err| os_error(err.to_string()))?;
            let instance = Self(handle);
            let result = match WaitForSingleObject(handle, 0) {
                WAIT_TIMEOUT => {
                    const WAIT_MS: u32 = 3_000;
                    log::info!(
                        "waiting up to {WAIT_MS} ms for the previous loomwm instance to release its mutex"
                    );
                    let start = Instant::now();
                    let result = WaitForSingleObject(handle, WAIT_MS);
                    log::info!(
                        "waited {} ms for the loomwm instance mutex",
                        start.elapsed().as_millis()
                    );
                    result
                }
                immediate => immediate,
            };
            match result {
                WAIT_OBJECT_0 => Ok(instance),
                WAIT_ABANDONED => {
                    log::warn!("the previous loomwm daemon ended without releasing its lock");
                    Ok(instance)
                }
                _ => Err(os_error("another loomwm daemon is already running")),
            }
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the instance owns this handle (and the mutex, taken on this thread) and closes it once.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn run(
    config: Config,
    reload_path: Option<PathBuf>,
    no_bar: bool,
    insights: Option<Insights>,
    channels: Channels,
    ready: mpsc::SyncSender<u32>,
) -> Result<()> {
    let instance = Instance::acquire()?;
    let mut message = MSG::default();
    // SAFETY: PeekMessageW creates the thread queue and can write one message into the buffer.
    let thread_id = unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    let window = events::NotificationWindow::create()?;
    let console = events::ConsoleHandler::install(thread_id)?;
    let hooks = events::Hooks::install()?;
    let commands = Sender {
        thread_id,
        inbox: Arc::clone(&channels.inbox),
    };
    let mut state = State::new(config, reload_path, no_bar, insights, move |command| {
        let _ = commands.post(Request::InputCommand(command));
    })?;
    // On unwind, flush and restore before waiting on IPC/input teardown.
    let pipe;
    let restore = RestoreOnExit(&channels);
    let flusher = state
        .insights
        .as_ref()
        .map(|insights| insights.start_flusher(loom_insights::store::FLUSH_EVERY));
    let mut animation_timer = AnimationTimer::default();
    state.scan()?;
    state.sync_foreground();
    state.refresh(None, &channels);
    animation_timer.sync();
    pipe = pipe::Server::start(
        Sender {
            thread_id,
            inbox: Arc::clone(&channels.inbox),
        },
        Arc::clone(&channels.updates),
        Arc::clone(&channels.ipc_stopping),
        state.reload_path.clone(),
    )
    .map_err(|error| os_error(format!("could not start IPC: {error}")))?;
    log::info!("window manager started");
    ready
        .send(thread_id)
        .map_err(|_| os_error("startup caller disconnected"))?;

    let mut event_batch = std::collections::VecDeque::new();
    let command_quit = 'messages: loop {
        // SAFETY: the buffer receives one message and is only read after GetMessageW succeeds.
        let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if status == -1 {
            return Err(os_error(::windows::core::Error::from_thread().to_string()));
        }
        if status == 0 || events::ending_session() {
            break false;
        }
        // WM_TIMER has low priority. Check active leases before dispatch too, but
        // do not read the clock on the idle path when nothing is being recorded.
        if state.capture_deadline.is_some() {
            state.check_capture(true);
        }
        match message.message {
            WAKE_REQUESTS if message.hwnd.is_invalid() => {
                let requests = lock(&channels.inbox)
                    .as_mut()
                    .map(std::mem::take)
                    .unwrap_or_default();
                for request in requests {
                    if events::ending_session() {
                        break 'messages false;
                    }
                    if state.request(request, &channels) {
                        break 'messages true;
                    }
                }
            }
            WAKE_EVENTS if message.hwnd.is_invalid() => {
                let mut foreground = None;
                let mut refresh = false;
                events::take(&mut event_batch);
                for event in event_batch.drain(..) {
                    if events::ending_session() {
                        break;
                    }
                    match event {
                        Event::Taskbar => {
                            state.taskbar.on_taskbar_created();
                            continue;
                        }
                        Event::Title(id)
                            if state
                                .metadata
                                .get(&id)
                                .is_some_and(|meta| windows::title_matches(id, &meta.title)) =>
                        {
                            continue;
                        }
                        Event::Display => state.update_monitors(),
                        Event::Inspect(id) | Event::Title(id) => state.inspect(id),
                        Event::Destroy(id) => state.remove(id, false),
                        Event::Minimize(id) => state.suspend(id),
                        Event::Foreground(id, tick) => {
                            // SAFETY: GetTickCount takes no arguments and shares the WinEvent time base.
                            if state
                                .focus_requests
                                .superseded(id, tick, unsafe { GetTickCount() })
                            {
                                log::debug!(
                                    "discarded superseded foreground event: HWND {} at tick {tick}",
                                    id.0
                                );
                                continue;
                            }
                            foreground = Some(id);
                            continue;
                        }
                    }
                    refresh = true;
                }
                if let Some(id) = foreground
                    && id == windows::id(focus::foreground())
                    && state.sync_focus(id)
                {
                    state.focus_history.focus(id);
                    refresh = true;
                }
                if refresh {
                    state.refresh(None, &channels);
                }
            }
            WM_TIMER if message.hwnd.is_invalid() && animation_timer.matches(message.wParam) => {
                windows::animate_frame(Instant::now(), false);
                events::ring_frame();
                state.sync_border();
            }
            WM_TIMER if message.hwnd.is_invalid() && state.quake_timer_matches(message.wParam) => {
                if state.poll_quake() {
                    state.refresh(None, &channels);
                }
            }
            WM_HOTKEY if message.hwnd.is_invalid() && state.capture_deadline.is_none() => {
                if let Some(command) = state.hotkeys.command(message.wParam.0 as i32)
                    && state.request(Request::Command(command), &channels)
                {
                    break true;
                }
            }
            _ => {
                // SAFETY: the message was obtained from this same thread's queue.
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        animation_timer.sync();
    };
    let started = Instant::now();
    log::info!("shutdown: WM message loop stopped");
    pipe::stop(&channels.ipc_stopping);
    shutdown_phase("input stop request", || state.input.request_stop());
    animation_timer.stop();
    if command_quit {
        // Start the UI farewell before restoring windows. Explicit quit still joins the daemon.
        drop(restore);
        shutdown_phase("Insights final flush", || drop(flusher));
    } else {
        // Console close may terminate the process as soon as restoration finishes.
        shutdown_phase("Insights final flush", || drop(flusher));
        drop(restore);
    }
    shutdown_phase("IPC teardown", || drop(pipe));
    shutdown_phase("taskbar restore", || state.taskbar.restore());
    shutdown_phase("WM state and native hooks", || {
        drop((state, hooks, console, window, instance))
    });
    log::info!(
        "shutdown: WM teardown {} ms total",
        started.elapsed().as_millis()
    );
    Ok(())
}

#[derive(Default)]
struct AnimationTimer(Option<usize>);

impl AnimationTimer {
    fn matches(&self, id: WPARAM) -> bool {
        self.0 == Some(id.0)
    }

    fn sync(&mut self) {
        if events::ending_session() || !(windows::animations_active() || events::ring_pending()) {
            self.stop();
        } else if self.0.is_none() {
            // SAFETY: this WM thread owns the queue. With no callback, ticks arrive as WM_TIMER.
            let id = unsafe { SetTimer(None, 0, 16, None) };
            if id == 0 {
                log::warn!("could not start the animation timer; placing windows immediately");
                windows::animate_frame(Instant::now(), true);
                events::ring_frame();
            } else {
                self.0 = Some(id);
            }
        }
    }

    fn stop(&mut self) {
        if let Some(id) = self.0.take() {
            // SAFETY: id is the thread timer created by sync, and is killed on the same thread.
            let _ = unsafe { KillTimer(None, id) };
        }
    }
}

impl Drop for AnimationTimer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ThreadTimer(usize);

impl ThreadTimer {
    fn start(interval_ms: u32) -> Option<Self> {
        // SAFETY: this timer belongs to the WM thread and delivers WM_TIMER to its queue.
        let id = unsafe { SetTimer(None, 0, interval_ms, None) };
        if id == 0 { None } else { Some(Self(id)) }
    }
}

impl Drop for ThreadTimer {
    fn drop(&mut self) {
        // SAFETY: timers are dropped on the same thread that created them.
        let _ = unsafe { KillTimer(None, self.0) };
    }
}

struct FocusTarget {
    id: WindowId,
    reason: &'static str,
    scheduled: Option<u32>,
}

struct PendingQuake {
    started: Instant,
    scheduled: u32,
    launch: QuakeLaunch,
    timer: ThreadTimer,
}

struct State {
    config: Config,
    bindings: Arc<[Binding]>,
    reload_path: Option<PathBuf>,
    no_bar: bool,
    insights: Option<Insights>,
    insight_key: Option<(WindowId, Option<String>)>,
    world: World,
    monitors: Vec<MonitorInfo>,
    appbar_bottoms: HashMap<MonitorId, i32>,
    metadata: Arc<HashMap<WindowId, WindowMeta>>,
    minimized_workspaces: HashMap<WindowId, (String, bool)>,
    palette_requests: u64,
    overview_requests: u64,
    welcome_requests: u64,
    settings_requests: u64,
    shared_config: Arc<Config>,
    capture_deadline: Option<Instant>,
    capture_timer: Option<ThreadTimer>,
    switcher_requests: [u64; 2],
    focus_history: FocusHistory,
    focus_requests: FocusRequests,
    overlay_visible: bool,
    pending_quake: Option<PendingQuake>,
    quake_focus: Option<FocusTarget>,
    dim: dim::Overlays,
    hotkeys: hotkeys::Hotkeys,
    input: input::InputLayer,
    taskbar: taskbar::Taskbars,
    accent: Option<u32>,
    border: border::Border,
}

impl State {
    fn new(
        config: Config,
        reload_path: Option<PathBuf>,
        no_bar: bool,
        insights: Option<Insights>,
        post: impl Fn(Command) + Send + Sync + 'static,
    ) -> Result<Self> {
        let world = World::new(config.layout.clone(), config.workspaces.clone());
        let monitors = monitors::all()?;
        let input = input::InputLayer::start(&config, post)?;
        let mut state = Self {
            bindings: Arc::from(config.keybindings.as_slice()),
            shared_config: Arc::new(config.clone()),
            config,
            reload_path,
            no_bar,
            insights,
            insight_key: None,
            world,
            monitors,
            appbar_bottoms: HashMap::new(),
            metadata: Arc::default(),
            minimized_workspaces: HashMap::new(),
            palette_requests: 0,
            overview_requests: 0,
            welcome_requests: 0,
            settings_requests: 0,
            capture_deadline: None,
            capture_timer: None,
            switcher_requests: [0; 2],
            focus_history: FocusHistory::default(),
            focus_requests: FocusRequests::default(),
            overlay_visible: false,
            pending_quake: None,
            quake_focus: None,
            dim: dim::Overlays::default(),
            hotkeys: hotkeys::Hotkeys::default(),
            input,
            taskbar: taskbar::Taskbars::new(),
            accent: None,
            border: border::Border::default(),
        };
        state.configure();
        Ok(state)
    }

    fn scan(&mut self) -> Result<()> {
        // EnumWindows reports topmost first; add in reverse so a new window does not cover it.
        let seed_history = self.focus_history.recent().is_empty();
        for id in windows::all()?.into_iter().rev() {
            if events::ending_session() {
                break;
            }
            self.inspect(id);
            if seed_history {
                self.focus_history.focus(id);
            }
        }
        Ok(())
    }

    fn apply_taskbar(&mut self) {
        let taskbar = &self.config.taskbar;
        // The config parser already rejected invalid colours.
        let rgba = taskbar.rgba().unwrap_or(0);
        self.taskbar.apply(taskbar.style, rgba, taskbar.hide);
    }

    fn update_monitors(&mut self) {
        self.read_monitors();
        self.reserve_bar();
    }

    fn read_monitors(&mut self) {
        match monitors::all() {
            Ok(monitors) => {
                self.appbar_bottoms
                    .retain(|id, _| monitors.iter().any(|monitor| monitor.id == *id));
                self.monitors = monitors;
            }
            Err(error) => log::warn!("{error}"),
        }
    }

    fn configure(&mut self) {
        if let Some(insights) = &self.insights {
            insights.set_enabled(self.config.insights.enabled);
        }
        self.reserve_bar();
        self.apply_taskbar();
        self.world
            .set_scratchpad_labels(self.config.scratchpads.labels.clone());
        self.world.set_quake_height(
            (!self.config.quake.command.trim().is_empty()).then_some(self.config.quake.height),
        );
        self.accent = self
            .config
            .border
            .enabled
            .then(|| {
                loom_config::normalize_hex_rgb(&self.config.border.color)
                    .as_deref()
                    .and_then(border_color)
            })
            .flatten();
        self.hotkeys
            .replace(&self.bindings, self.capture_deadline.is_some());
    }

    fn reserve_bar(&mut self) {
        let mut layout_monitors = self.monitors.clone();
        if self.config.bar.enabled && !self.no_bar {
            for (index, monitor) in layout_monitors.iter_mut().enumerate() {
                if !self.config.bar.monitor_enabled(index) {
                    continue;
                }
                let height = top_bar_rect(
                    monitor.bounds,
                    self.config.bar.height,
                    monitors::dpi(monitor.id),
                )
                .h;
                monitor.work_area = layout_work_area(
                    monitor.work_area,
                    height,
                    self.appbar_bottoms.get(&monitor.id).copied(),
                    // Preserve the extra spacing below the bar for legacy gap-only files.
                    if self.config.layout.outer_gap.is_none() {
                        self.config.layout.perimeter_gap()
                    } else {
                        0
                    },
                );
            }
        }
        self.world.set_monitors(layout_monitors);
    }

    fn inspect(&mut self, id: WindowId) {
        if windows::minimized(id) {
            self.suspend(id);
            return;
        }
        let Some(candidate) = windows::inspect(id) else {
            self.remove(id, true);
            return;
        };
        let mut rules = candidate.rules(&self.config);
        match self.adoption(id, &candidate, &rules) {
            Adoption::Ignore => {
                self.remove(id, true);
                return;
            }
            Adoption::Quake => {
                if self.adopt_quake(id, &candidate) {
                    return;
                }
                rules = candidate.rules(&self.config);
            }
            Adoption::Workspace => {}
        }
        if !self.metadata.contains_key(&id) {
            let snapshot = self.world.snapshot();
            let suspended = self.minimized_workspaces.remove(&id);
            let (workspace, floating) = suspended.as_ref().map_or_else(
                || {
                    (
                        super::decisions::adoption_workspace(
                            candidate.original.rect,
                            rules.workspace,
                            &snapshot.monitors,
                        ),
                        rules.float.unwrap_or(false),
                    )
                },
                |(workspace, floating)| (Some(workspace.as_str()), *floating),
            );
            // World takes its new-column width from the current layout settings.
            let width = rules.width.filter(|_| !floating);
            if let Some(width) = width {
                let mut settings = self.config.layout.clone();
                settings.default_width = width;
                self.world.set_settings(settings);
            }
            let added = if floating {
                self.world.add_floating_window(id, workspace)
            } else {
                self.world.add_window(id, workspace)
            };
            if width.is_some() {
                self.world.set_settings(self.config.layout.clone());
            }
            if !added || events::ending_session() {
                return;
            }
            windows::remember(id, candidate.original, floating);
            self.focus_history.track(id);
        }
        if self.metadata.get(&id) != Some(&candidate.meta) {
            Arc::make_mut(&mut self.metadata).insert(id, candidate.meta);
        }
    }

    fn adoption(
        &self,
        id: WindowId,
        candidate: &windows::Candidate,
        rules: &RuleMatch<'_>,
    ) -> Adoption {
        let pending = self
            .pending_quake
            .as_ref()
            .filter(|_| !self.metadata.contains_key(&id))
            .map(|pending| (&pending.launch, pending.started.elapsed()));
        window_adoption(
            pending,
            id,
            candidate.original.pid,
            &candidate.meta.process_path,
            rules,
        )
    }

    fn adopt_quake(&mut self, id: WindowId, candidate: &windows::Candidate) -> bool {
        if !self.world.adopt_quake(id) {
            return false;
        }
        let scheduled = self.pending_quake.take().map(|pending| pending.scheduled);
        self.quake_focus = Some(FocusTarget {
            id,
            reason: "Quake window adoption",
            scheduled,
        });
        windows::remember(id, candidate.original, true);
        self.focus_history.track(id);
        Arc::make_mut(&mut self.metadata).insert(id, candidate.meta.clone());
        true
    }

    fn quake_timer_matches(&self, id: WPARAM) -> bool {
        self.pending_quake
            .as_ref()
            .is_some_and(|pending| pending.timer.0 == id.0)
    }

    fn expire_quake(&mut self) {
        if let Some(pending) = &self.pending_quake
            && !QuakeLaunch::pending(pending.started.elapsed())
        {
            log::warn!(
                "Quake terminal {:?} did not open a new manageable window before the timeout",
                pending.launch.executable
            );
            self.pending_quake = None;
        }
    }

    fn poll_quake(&mut self) -> bool {
        self.expire_quake();
        let Some(pending) = &self.pending_quake else {
            return false;
        };
        // A show event can arrive before a window meets the manageability checks. Retry only
        // new windows, without applying any ordinary workspace rules during this scan.
        let Ok(ids) = windows::all() else {
            return false;
        };
        for id in ids {
            if pending.launch.existing.contains(&id)
                || self.metadata.contains_key(&id)
                || windows::minimized(id)
            {
                continue;
            }
            if let Some(candidate) = windows::inspect(id)
                && self.adoption(id, &candidate, &candidate.rules(&self.config)) == Adoption::Quake
            {
                return self.adopt_quake(id, &candidate);
            }
        }
        false
    }

    fn launch_quake(&mut self) {
        self.expire_quake();
        if self.pending_quake.is_some() {
            return;
        }
        let existing = match windows::all() {
            Ok(ids) => ids.into_iter().collect(),
            Err(error) => {
                log::warn!("could not enumerate existing windows before starting Quake: {error}");
                return;
            }
        };
        let Some(timer) = ThreadTimer::start(100) else {
            log::warn!("could not start the Quake window discovery timer");
            return;
        };
        let started = Instant::now();
        let scheduled = focus::tick();
        let executable = self.config.quake.command.trim();
        match process::Command::new(executable).spawn() {
            Ok(child) => {
                self.pending_quake = Some(PendingQuake {
                    started,
                    scheduled,
                    launch: QuakeLaunch {
                        pid: child.id(),
                        executable: executable.to_owned(),
                        existing,
                    },
                    timer,
                });
            }
            Err(error) => log::warn!("could not start Quake terminal: {error}"),
        }
    }

    fn remove(&mut self, id: WindowId, restore: bool) {
        if self
            .quake_focus
            .as_ref()
            .is_some_and(|target| target.id == id)
        {
            self.quake_focus = None;
        }
        if self.metadata.contains_key(&id) {
            Arc::make_mut(&mut self.metadata).remove(&id);
        }
        self.focus_history.forget(id);
        self.world.remove_window(id);
        self.minimized_workspaces.remove(&id);
        windows::release(id, restore);
    }

    fn suspend(&mut self, id: WindowId) {
        windows::cancel_animation(id);
        if self.world.floating_mode(id) != FloatingMode::Workspace {
            if self
                .quake_focus
                .as_ref()
                .is_some_and(|target| target.id == id)
            {
                self.quake_focus = None;
            }
            self.world.park_overlay(id);
            windows::border(id, windows::DEFAULT_BORDER);
            return;
        }
        if let Some(workspace) = self.world.workspace_of(id) {
            self.minimized_workspaces
                .insert(id, (workspace.to_owned(), self.world.is_floating(id)));
            Arc::make_mut(&mut self.metadata).remove(&id);
            self.focus_history.forget(id);
            self.world.remove_window(id);
            windows::border(id, windows::DEFAULT_BORDER);
        }
    }

    fn sync_foreground(&mut self) {
        self.sync_focus(windows::id(focus::foreground()));
    }

    fn sync_focus(&mut self, id: WindowId) -> bool {
        if !self.metadata.contains_key(&id)
            || !windows::inspect(id)
                .is_some_and(|candidate| candidate.rules(&self.config).ignore != Some(true))
        {
            return false;
        }
        self.world.on_focus(id)
    }

    fn start_capture(&mut self) {
        let (deadline, timer) = start_lease(Instant::now(), || {
            ThreadTimer::start(CAPTURE_TIMEOUT.as_millis() as u32)
        });
        if timer.is_none() {
            static WARN: std::sync::Once = std::sync::Once::new();
            WARN.call_once(|| {
                log::warn!(
                    "could not arm the key capture timer; the message loop will check its deadline"
                );
            });
        }
        self.capture_timer = timer;
        if self.capture_deadline.replace(deadline).is_none() {
            self.hotkeys.replace(&self.bindings, true);
            self.input.set_capture(true);
        }
    }

    fn stop_capture(&mut self) {
        if self.capture_deadline.take().is_some() {
            self.capture_timer = None;
            self.hotkeys.replace(&self.bindings, false);
            self.input.set_capture(false);
        }
    }

    fn check_capture(&mut self, connected: bool) {
        if let Some(reason) = end_reason(self.capture_deadline, Instant::now(), connected) {
            log::info!("key capture ended: {reason}");
            self.stop_capture();
        }
    }

    fn request(&mut self, request: Request, channels: &Channels) -> bool {
        let target = match request {
            Request::InputCommand(command) => {
                return self.capture_deadline.is_none()
                    && self.request(Request::Command(command), channels);
            }
            Request::Command(command) => {
                if let Some(insights) = &self.insights
                    && !matches!(command, Command::Quit)
                {
                    insights.command(command_verb(&command).as_str());
                }
                let effects = self.world.execute(&command);
                if effects.quit {
                    log::info!("shutdown: quit requested");
                    pipe::stop(&channels.ipc_stopping);
                    return true;
                }
                if let Some(id) = effects.close {
                    windows::close(id);
                }
                if let Some(command_line) = effects.exec
                    && let Err(error) = process::Command::new("cmd.exe")
                        .args(["/D", "/C"])
                        .raw_arg(command_line)
                        .spawn()
                {
                    log::warn!("could not launch command: {error}");
                }
                if effects.launch_quake {
                    self.launch_quake();
                }
                if effects.reload {
                    self.reload();
                }
                if effects.toggle_bar {
                    self.config.bar.enabled = !self.config.bar.enabled;
                    self.reserve_bar();
                }
                if effects.toggle_palette {
                    self.palette_requests = self.palette_requests.wrapping_add(1);
                }
                if effects.toggle_overview {
                    self.overview_requests = self.overview_requests.wrapping_add(1);
                }
                if effects.show_welcome {
                    self.welcome_requests = self.welcome_requests.wrapping_add(1);
                }
                if effects.show_settings {
                    self.settings_requests = self.settings_requests.wrapping_add(1);
                }
                if let Some(step) = effects.window_switcher {
                    let counter = &mut self.switcher_requests[match step {
                        Step::Next => 0,
                        Step::Prev => 1,
                    }];
                    *counter = counter.wrapping_add(1);
                }
                if effects.toggle_dim {
                    self.config.dim.enabled = !self.config.dim.enabled;
                }
                effects.focus.map(|id| FocusTarget {
                    id,
                    reason: "command effect",
                    scheduled: None,
                })
            }
            Request::Focus(id, scheduled) => {
                let target = FocusTarget {
                    id,
                    reason: "focus request",
                    scheduled: Some(scheduled),
                };
                if focus::blocked(windows::hwnd(id), target.reason, target.scheduled) {
                    return false;
                }
                self.world.on_focus(id).then_some(target)
            }
            Request::AppBarPosition(monitor, bottom) => {
                if let Some(bottom) = bottom {
                    self.appbar_bottoms.insert(monitor, bottom);
                } else {
                    self.appbar_bottoms.remove(&monitor);
                }
                self.update_monitors();
                None
            }
            Request::OverlayVisibility(visible) => {
                self.overlay_visible = visible;
                None
            }
            Request::CaptureKeys(capture) => {
                if capture {
                    self.start_capture();
                } else {
                    self.stop_capture();
                }
                None
            }
            Request::CaptureDisconnected => {
                self.check_capture(false);
                None
            }
            Request::IpcCommand(command, accepted) => {
                let quit = self.request(Request::Command(command), channels);
                let _ = accepted.send(());
                return quit;
            }
        };
        self.refresh(target, channels);
        false
    }

    fn reload(&mut self) {
        let Some(path) = &self.reload_path else {
            log::warn!("no config file is available to reload");
            return;
        };
        match Config::load(path) {
            Ok(mut config) => {
                if config.workspaces != self.config.workspaces {
                    log::warn!("workspace configuration changes require restarting loomwm");
                    config.workspaces.clone_from(&self.config.workspaces);
                }
                if config.quake.command != self.config.quake.command {
                    self.pending_quake = None;
                }
                if *self.bindings != config.keybindings {
                    self.bindings = Arc::from(config.keybindings.as_slice());
                }
                self.config = config;
                self.world.set_settings(self.config.layout.clone());
                self.configure();
                self.input.reconfigure(&self.config);
                if let Err(error) = self.scan() {
                    log::warn!("could not rediscover windows after reload: {error}");
                }
                self.sync_foreground();
                log::info!("configuration reloaded");
            }
            Err(error) => {
                log::warn!("could not reload configuration: {error}");
                crate::show_notice(
                    "loomwm: configuration not reloaded",
                    &format!("{error}\n\nloomwm keeps running with the previous configuration."),
                );
            }
        }
    }

    /// Reports the focused managed window to the activity statistics when it or its workspace
    /// changed; refreshes that change nothing cost two comparisons.
    fn record_focus(&mut self, foreground: Option<WindowId>) {
        let Some(insights) = &self.insights else {
            return;
        };
        let workspace = foreground.and_then(|id| self.world.workspace_of(id));
        let unchanged = match (&self.insight_key, foreground) {
            (None, None) => true,
            (Some((id, known)), Some(now)) => *id == now && known.as_deref() == workspace,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.insight_key = foreground.map(|id| (id, workspace.map(str::to_owned)));
        insights.observe(foreground.map(|id| {
            Focus {
                window: id.0,
                app: app_name(
                    self.metadata
                        .get(&id)
                        .map_or("", |meta| meta.process_path.as_str()),
                ),
                workspace: workspace.unwrap_or("?").to_owned(),
            }
        }));
    }

    fn sync_border(&mut self) {
        if self.config.border.width == 1 {
            self.border.sync(None);
            return;
        }
        let id = windows::id(focus::foreground());
        let target = self
            .accent
            .filter(|_| self.metadata.contains_key(&id) && !self.overlay_visible)
            .map(|color| (id, color, self.config.border.width));
        self.border.sync(target);
    }

    fn refresh(&mut self, target: Option<FocusTarget>, channels: &Channels) {
        let adopted = self.quake_focus.take().filter(|target| {
            if focus::blocked(windows::hwnd(target.id), target.reason, target.scheduled) {
                self.world.park_overlay(target.id);
                false
            } else {
                self.world.on_focus(target.id)
            }
        });
        let target = adopted.or(target);
        if let Some(target) = &target
            && self.world.floating_mode(target.id) != FloatingMode::Workspace
            && !focus::blocked(windows::hwnd(target.id), target.reason, target.scheduled)
        {
            windows::restore_minimized(target.id);
        }
        let pass = windows::PlacementPass {
            screen: monitors::screen(),
            monitors: &self.monitors,
            now: Instant::now(),
            duration: windows::animation_duration(&self.config),
        };
        for placement in self.world.layout() {
            if events::ending_session() {
                return;
            }
            pass.apply(
                placement,
                self.world.floating_mode(placement.id),
                self.world.is_fullscreen(placement.id),
            );
        }
        if pass.duration.is_zero() {
            windows::animate_frame(pass.now, true);
        }
        if events::ending_session() {
            return;
        }
        if let Some(target) = target {
            let tick = focus::tick();
            if focus::activate(windows::hwnd(target.id), target.reason, target.scheduled) {
                self.focus_requests.record(target.id, tick);
            }
        }
        let foreground = windows::id(focus::foreground());
        let managed_foreground = (self.metadata.contains_key(&foreground)
            && !crate::window_process::is_own(windows::hwnd(foreground)))
        .then_some(foreground);
        self.focus_history.focus(foreground);
        self.record_focus(managed_foreground);
        self.dim.sync(
            &self.monitors,
            dim_target(
                self.config.dim.enabled,
                self.config.dim.strength,
                self.overlay_visible,
                managed_foreground,
            ),
        );
        for &id in self.metadata.keys() {
            if events::ending_session() {
                return;
            }
            let color = self
                .accent
                .filter(|_| id == foreground && self.config.border.width == 1);
            windows::border(id, color.unwrap_or(windows::DEFAULT_BORDER));
        }

        self.sync_border();
        if *self.shared_config != self.config {
            self.shared_config = Arc::new(self.config.clone());
        }
        let update = Update {
            snapshot: self.world.snapshot(),
            windows: Arc::clone(&self.metadata),
            palette_requests: self.palette_requests,
            overview_requests: self.overview_requests,
            welcome_requests: self.welcome_requests,
            settings_requests: self.settings_requests,
            config: Arc::clone(&self.shared_config),
            switcher_requests: self.switcher_requests,
            recent_windows: self
                .focus_history
                .recent()
                .iter()
                .copied()
                .filter(|&id| {
                    self.world.floating_mode(id) == FloatingMode::Workspace
                        || self.world.workspace_of(id).is_some()
                })
                .collect(),
            managed_foreground,
            bindings: Arc::clone(&self.bindings),
        };
        let mut updates = lock(&channels.updates);
        if updates.latest.as_ref() != Some(&update) {
            let state_changed = updates.latest.as_ref().is_none_or(|latest| {
                latest.snapshot != update.snapshot || latest.windows != update.windows
            });
            // Pipe subscriptions expose state, not the local UI's requests, focus history or bindings.
            updates.listeners.retain(|listener| {
                (!state_changed && matches!(listener, Listener::Pipe(_))) || listener.send(&update)
            });
            updates.latest = Some(update);
        }
    }
}

/// The first word of a command, as `focus` for `focus left`.
fn command_verb(command: &Command) -> String {
    command
        .to_string()
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// `firefox.exe` from a full executable path; `unknown` when Windows denied access.
fn app_name(path: &str) -> String {
    let name = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if name.is_empty() {
        "unknown".to_owned()
    } else {
        name
    }
}

fn os_error(message: impl Into<String>) -> Error {
    Error::Os(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insights_keep_only_the_verb_and_the_executable_name() {
        assert_eq!(command_verb(&"focus left".parse().unwrap()), "focus");
        assert_eq!(command_verb(&"workspace 3".parse().unwrap()), "workspace");
        assert_eq!(command_verb(&Command::Close), "close");
        assert_eq!(
            app_name(r"C:\Program Files\Mozilla\Firefox.EXE"),
            "firefox.exe"
        );
        assert_eq!(app_name(""), "unknown");
    }
}
