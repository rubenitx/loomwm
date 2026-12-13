use std::{
    fs::{self, File, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use loom_win32::protocol::config::{Config, ConfigEdit, ConfigEditor};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::ReloadPhase;

const KEEP: usize = 5;
const PREFIX: &str = "config.toml.loomc-";
const SUFFIX: &str = ".bak.json";

type Reload<'a> = dyn FnMut(&Path, ReloadPhase) -> Result<(), String> + 'a;

pub(super) struct Policy<'a> {
    pub dry_run: bool,
    pub include_token: bool,
    pub expected_token: Option<&'a str>,
}

pub(super) fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| error.to_string())
}

pub(super) fn edit(
    path: &Path,
    before: &str,
    edit: &ConfigEdit,
    policy: Policy<'_>,
    reload: &mut Reload<'_>,
) -> Result<Value, String> {
    let mut editor = ConfigEditor::parse(before).map_err(|e| e.to_string())?;
    editor.apply(edit).map_err(|e| e.to_string())?;
    commit(path, before, editor, policy, None, reload)
}

pub(super) fn undo(
    path: &Path,
    token: &str,
    policy: Policy<'_>,
    reload: &mut Reload<'_>,
) -> Result<Value, String> {
    let backups = backups(path)?;
    let Some((latest, file)) = backups.last().filter(|(latest, _)| latest == token) else {
        return Err("undo token is not the latest backup".into());
    };
    let backup = serde_json::from_str::<Value>(&read(file)?).map_err(|error| error.to_string())?;
    let old = backup["before"].as_str().ok_or("invalid backup")?;
    let current = read(path)?;
    if backup["after"].as_str() != Some(&current) {
        return Err("config changed since this backup; refusing to overwrite it".into());
    }
    old.parse::<Config>().map_err(|e| e.to_string())?;
    let editor = ConfigEditor::parse(old).map_err(|e| e.to_string())?;
    commit(path, &current, editor, policy, Some(latest), reload)
}

fn backup_name(token: &str) -> String {
    format!("{PREFIX}{token}{SUFFIX}")
}

fn backups(path: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let parent = path.parent().ok_or("no config directory")?;
    let mut backups: Vec<(String, PathBuf)> = Vec::new();
    for result in fs::read_dir(parent).map_err(|error| error.to_string())? {
        let entry = result.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let token = name
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX));
        if let Some(token) = token.filter(|token| {
            token.len() == 20
                && token.bytes().all(|byte| byte.is_ascii_digit())
                && token.parse::<u64>().is_ok()
        }) && entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            backups.push((token.into(), entry.path()));
        }
    }
    backups.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(backups)
}

const LOCK: &str = "config.toml.loomc.lock";

struct WriteLock {
    _file: File,
}

impl WriteLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        let lock = path.with_file_name(LOCK);
        let acquire = || -> std::io::Result<File> {
            if fs::symlink_metadata(&lock).is_ok_and(|metadata| !metadata.is_file()) {
                return Err(std::io::Error::other("lock path is not a regular file"));
            }
            // Keep the file in place: deleting it can let two writers lock different files.
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(lock)?;
            // The OS releases the lock on exit; any record we can lock is already stale.
            file.try_lock()?;
            let acquired = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            file.set_len(0)?;
            writeln!(file, "{} {}", std::process::id(), acquired.as_secs())?;
            file.flush()?;
            Ok(file)
        };
        acquire()
            .map(|file| Self { _file: file })
            .map_err(|error| format!("could not lock config: {error}"))
    }
}

fn commit(
    path: &Path,
    before: &str,
    editor: ConfigEditor,
    policy: Policy<'_>,
    undo_token: Option<&str>,
    reload: &mut Reload<'_>,
) -> Result<Value, String> {
    let after = editor.text();
    let diff = diff(before, &after);
    let token = if policy.include_token || policy.expected_token.is_some() {
        let mut digest = Sha256::new();
        digest.update((before.len() as u64).to_le_bytes());
        digest.update(before);
        digest.update(&after);
        use std::fmt::Write as _;
        let mut token = String::with_capacity(64);
        for byte in digest.finalize() {
            let _ = write!(token, "{byte:02x}");
        }
        Some(token)
    } else {
        None
    };
    if policy
        .expected_token
        .is_some_and(|expected| Some(expected) != token.as_deref())
    {
        return Err("config changed since this plan; make a new preview".into());
    }
    if policy.dry_run || before == after {
        let mut preview = json!({"dry_run": policy.dry_run, "applied": false, "diff": diff});
        if policy.include_token && before != after {
            preview["plan_token"] = json!(token);
        }
        return Ok(preview);
    }
    reload(path, ReloadPhase::Check)?;
    let _lock = WriteLock::acquire(path)?;
    let backups = backups(path)?;
    if undo_token.is_some_and(|token| backups.last().is_none_or(|(latest, _)| latest != token)) {
        return Err("undo token is not the latest backup".into());
    }
    if read(path)? != before {
        return Err("config changed during the operation; try another preview".into());
    }
    let next = backups
        .last()
        .and_then(|(latest, _)| latest.parse::<u64>().ok())
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("backup token overflow")?;
    let token = format!("{next:020}");
    let backup = path.with_file_name(backup_name(&token));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
        .map_err(|error| error.to_string())?;
    let saved = (|| {
        serde_json::to_writer(&mut file, &json!({"before": before, "after": after}))?;
        file.flush()?;
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = saved {
        let _ = fs::remove_file(&backup);
        return Err(error.to_string());
    }
    if let Err(error) = editor.save(path) {
        return Err(save_failure(path, before, &backup, &error.to_string()));
    }
    let mut result = json!({"dry_run": false, "applied": true, "diff": diff, "undo_token": token});
    match reload(path, ReloadPhase::Reload) {
        Ok(()) => result["reload_requested"] = json!(true),
        Err(error) => result["reload_error"] = json!(error),
    }
    let excess = (backups.len() + 1).saturating_sub(KEEP);
    for (_, path) in backups.into_iter().take(excess) {
        if let Err(error) = fs::remove_file(path) {
            result["backup_warning"] = json!(format!("could not prune an old backup: {error}"));
        }
    }
    Ok(result)
}

pub(super) fn save_failure(path: &Path, before: &str, backup: &Path, error: &str) -> String {
    if read(path).is_ok_and(|current| current == before) && fs::remove_file(backup).is_ok() {
        error.to_owned()
    } else {
        format!("{error}; recovery backup retained at {}", backup.display())
    }
}

fn diff(before: &str, after: &str) -> String {
    if before == after {
        return "No changes.".into();
    }
    use std::fmt::Write as _;
    let old: Vec<_> = before.split_inclusive('\n').collect();
    let new: Vec<_> = after.split_inclusive('\n').collect();
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old = &old[start..old.len() - tail];
    let new = &new[start..new.len() - tail];
    let mut result = format!(
        "--- config.toml (current)\n+++ config.toml (proposed)\n@@ line {} @@\n",
        start + 1
    );
    for (lines, prefix) in [(old, '-'), (new, '+')] {
        for line in lines {
            let _ = writeln!(result, "{prefix}{}", line.trim_end_matches('\n'));
        }
    }
    result
}
