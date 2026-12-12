use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use loom_config::{Config, DEFAULT_TOML};

pub fn config(
    explicit: Option<PathBuf>,
    dry_run: bool,
) -> Result<(Config, PathBuf), Box<dyn std::error::Error>> {
    if let Some(path) = explicit {
        return Ok((Config::load(&path)?, path));
    }

    let path = Config::default_path().ok_or_else(|| io::Error::other("APPDATA is not set"))?;
    if !path.try_exists()? {
        if dry_run {
            return Ok((Config::default(), path));
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => file.write_all(DEFAULT_TOML.as_bytes())?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok((Config::load(&path)?, path))
}

struct FileLogger(Mutex<File>);

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata())
            && let Ok(mut file) = self.0.lock()
        {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            let _ = writeln!(
                file,
                "{}.{:03} {} {}: {}",
                time.as_secs(),
                time.subsec_millis(),
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.0.lock() {
            let _ = file.flush();
        }
    }
}

pub fn init_log() -> io::Result<()> {
    static LOGGER: OnceLock<FileLogger> = OnceLock::new();
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|p| !p.is_empty())
        .ok_or_else(|| io::Error::other("LOCALAPPDATA is not set"))?;
    let dir = PathBuf::from(base).join("loomwm");
    fs::create_dir_all(&dir)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("loomwm.log"))?;
    log::set_logger(LOGGER.get_or_init(|| FileLogger(Mutex::new(file))))
        .map_err(|error| io::Error::other(error.to_string()))?;
    log::set_max_level(log::LevelFilter::Info);
    Ok(())
}
