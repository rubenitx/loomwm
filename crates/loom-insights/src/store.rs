//! Files and sharing: the atomic JSON store, the shared handle and the 5-minute flusher.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::JoinHandle,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    date::Moment,
    recorder::{Data, Focus, Recorder},
    report,
    summary::Summary,
};

/// How often a changed store is written while loomwm runs.
pub const FLUSH_EVERY: Duration = Duration::from_secs(300);

/// What the clock says: the moment and the seconds since the last keyboard or mouse input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub now: Moment,
    pub idle_secs: u64,
}

pub type Clock = fn() -> Reading;

/// `%LOCALAPPDATA%\loomwm`, where `insights.json` and `state.json` live.
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("loomwm"))
}

pub fn insights_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("insights.json"))
}

pub fn state_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("state.json"))
}

/// Writes `text` to a temporary sibling and renames it over `path`, so a crash never leaves
/// a half-written file.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Small facts about the user's last run, kept apart from the statistics so clearing or
/// disabling insights never forgets which version was announced.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_seen_version: Option<String>,
}

impl State {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(
            path,
            &serde_json::to_string(self).map_err(io::Error::other)?,
        )
    }
}

struct Inner {
    recorder: Mutex<Recorder>,
    path: Option<PathBuf>,
    clock: Clock,
    stop: Mutex<bool>,
    wake: Condvar,
    /// Serializes snapshot-and-write so a flush can never publish data a later clear removed.
    io: Mutex<()>,
}

/// The activity store shared by the window manager (which records) and the settings window
/// (which reads). Cloning shares it.
#[derive(Clone)]
pub struct Insights(Arc<Inner>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Insights {
    /// Loads the stored days from `path` (missing or unreadable: empty).
    pub fn open(path: Option<PathBuf>, enabled: bool, clock: Clock) -> Self {
        let now = clock().now;
        let mut data = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map_or_else(Data::default, |text| Data::from_json(&text));
        data.prune(now.day());
        Self(Arc::new(Inner {
            recorder: Mutex::new(Recorder::new(data, enabled)),
            path,
            clock,
            stop: Mutex::new(false),
            wake: Condvar::new(),
            io: Mutex::new(()),
        }))
    }

    fn recorder(&self) -> MutexGuard<'_, Recorder> {
        lock(&self.0.recorder)
    }

    pub fn observe(&self, focus: Option<Focus>) {
        let reading = (self.0.clock)();
        self.recorder()
            .observe(reading.now, reading.idle_secs, focus);
    }

    pub fn command(&self, verb: &str) {
        self.recorder().command((self.0.clock)().now, verb);
    }

    pub fn set_enabled(&self, enabled: bool) {
        let reading = (self.0.clock)();
        self.recorder()
            .set_enabled(enabled, reading.now, reading.idle_secs);
    }

    /// The current moment on the statistics' clock (local day and hour).
    pub fn now(&self) -> Moment {
        (self.0.clock)().now
    }

    pub fn enabled(&self) -> bool {
        self.recorder().enabled()
    }

    /// The last `span` days, including the window that has the focus right now.
    pub fn summary(&self, span: u32) -> Summary {
        let reading = (self.0.clock)();
        let mut recorder = self.recorder();
        recorder.settle(reading.now, reading.idle_secs);
        Summary::of(recorder.data(), reading.now.day(), span)
    }

    /// The report file name and its Markdown, for today.
    pub fn report(&self, version: &str) -> (String, String) {
        let reading = (self.0.clock)();
        let mut recorder = self.recorder();
        recorder.settle(reading.now, reading.idle_secs);
        let today = reading.now.day();
        (
            report::file_name(today),
            report::markdown(recorder.data(), today, version),
        )
    }

    /// Forgets everything, in memory and on disk.
    pub fn clear(&self) -> io::Result<()> {
        let reading = (self.0.clock)();
        self.recorder().clear(reading.now);
        self.write(true)
    }

    /// Writes the store when it changed since the last write.
    pub fn flush(&self) -> io::Result<()> {
        self.write(false)
    }

    fn write(&self, force: bool) -> io::Result<()> {
        let Some(path) = &self.0.path else {
            return Ok(());
        };
        let _io = lock(&self.0.io);
        let reading = (self.0.clock)();
        let json = {
            let mut recorder = self.recorder();
            recorder.settle(reading.now, reading.idle_secs);
            if !recorder.take_dirty() && !force {
                return Ok(());
            }
            let mut data = recorder.data().clone();
            data.prune(reading.now.day());
            data.to_json()
        };
        write_atomic(path, &json)
    }

    /// Starts the thread that flushes every `period`. Dropping the guard stops it and flushes
    /// one last time. The thread sleeps on a condition variable, so it costs nothing in between.
    pub fn start_flusher(&self, period: Duration) -> Flusher {
        let insights = self.clone();
        let thread = std::thread::Builder::new()
            .name("loomwm-insights".into())
            .spawn(move || {
                let inner = &insights.0;
                let mut stopped = lock(&inner.stop);
                loop {
                    let (guard, timeout) = inner
                        .wake
                        .wait_timeout_while(stopped, period, |stopped| !*stopped)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    stopped = guard;
                    if *stopped {
                        return;
                    }
                    if timeout.timed_out() {
                        drop(stopped);
                        if let Err(error) = insights.flush() {
                            log::warn!("insights flush failed: {error}");
                        }
                        stopped = lock(&inner.stop);
                    }
                }
            })
            .ok();
        Flusher {
            insights: self.clone(),
            thread,
        }
    }
}

/// Stops the flusher thread and writes the store when dropped.
pub struct Flusher {
    insights: Insights,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Flusher {
    fn drop(&mut self) {
        *lock(&self.insights.0.stop) = true;
        self.insights.0.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = self.insights.flush();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;

    static NOW: AtomicI64 = AtomicI64::new(0);

    fn clock() -> Reading {
        Reading {
            now: Moment {
                unix: NOW.load(Ordering::SeqCst),
                utc_offset: 0,
            },
            idle_secs: 0,
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("loom-insights-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn focus(app: &str) -> Option<Focus> {
        Some(Focus {
            window: 1,
            app: app.into(),
            workspace: "1".into(),
        })
    }

    // The clock is a process-wide value, so the stateful tests run in one test.
    #[test]
    fn the_store_flushes_only_when_changed_survives_a_restart_and_clears() {
        let scratch = Scratch::new("store");
        let path = scratch.0.join("nested").join("insights.json");
        NOW.store(86_400 * 100, Ordering::SeqCst);
        let insights = Insights::open(Some(path.clone()), true, clock);
        insights.flush().unwrap();
        assert!(!path.exists(), "nothing changed, nothing written");
        insights.observe(focus("code.exe"));
        NOW.fetch_add(600, Ordering::SeqCst);
        insights.command("focus");
        insights.flush().unwrap();
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.contains("code.exe"), "{written}");
        assert!(!scratch.0.join("nested").join("insights.json.tmp").exists());
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        insights.flush().unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);

        NOW.fetch_add(300, Ordering::SeqCst);
        assert_eq!(insights.summary(1).focus_secs, 900);
        let (name, text) = insights.report("0.1.0");
        assert_eq!(name, "loomwm-report-1970-04-11.md");
        assert!(text.contains("code.exe"));

        let reopened = Insights::open(Some(path.clone()), true, clock);
        assert_eq!(reopened.summary(1).focus_secs, 600);
        assert_eq!(reopened.summary(1).commands, [("focus".to_owned(), 1)]);

        insights.clear().unwrap();
        assert!(insights.summary(30).is_empty());
        assert!(
            Data::from_json(&fs::read_to_string(&path).unwrap())
                .days
                .is_empty()
        );

        insights.set_enabled(false);
        insights.command("focus");
        assert!(!insights.enabled());
        assert!(insights.summary(1).is_empty());

        let guard = insights.start_flusher(Duration::from_millis(20));
        insights.set_enabled(true);
        insights.command("workspace");
        std::thread::sleep(Duration::from_millis(250));
        assert!(fs::read_to_string(&path).unwrap().contains("workspace"));
        insights.command("close");
        drop(guard);
        assert!(
            fs::read_to_string(&path).unwrap().contains("close"),
            "flush on stop"
        );
    }

    #[test]
    fn unreadable_files_open_empty_and_state_round_trips_atomically() {
        let scratch = Scratch::new("files");
        let bad = scratch.0.join("insights.json");
        fs::write(&bad, "{ not json").unwrap();
        assert!(
            Insights::open(Some(bad), true, clock)
                .summary(30)
                .is_empty()
        );
        assert!(Insights::open(None, true, clock).flush().is_ok());
        let path = scratch.0.join("state.json");
        assert_eq!(State::load(&path), State::default());
        let state = State {
            last_seen_version: Some("0.1.0".into()),
        };
        state.save(&path).unwrap();
        assert_eq!(State::load(&path), state);
        fs::write(&path, "xx").unwrap();
        assert_eq!(State::load(&path), State::default());
    }
}
