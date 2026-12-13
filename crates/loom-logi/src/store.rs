use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde_json::Value;

use crate::{APP_VERSION, Action, Agent, ControlId, Device, Error, Plan, Versions, document};

static MUTATION: Mutex<()> = Mutex::new(());

/// Options+ settings database and the agent controlling it.
pub struct Settings<'a> {
    db: PathBuf,
    agent: &'a dyn Agent,
    keep: NonZeroUsize,
}

impl<'a> Settings<'a> {
    pub fn new(db: PathBuf, agent: &'a dyn Agent) -> Self {
        Self {
            db,
            agent,
            keep: NonZeroUsize::new(5).unwrap(),
        }
    }

    pub fn with_backup_limit(mut self, keep: NonZeroUsize) -> Self {
        self.keep = keep;
        self
    }

    pub fn versions(&self) -> Result<Versions, Error> {
        let app = self.check_app()?;
        let row = read(&open_read(&self.db)?)?;
        Ok(Versions {
            app,
            schema: document::schema(&row.doc)?,
        })
    }

    pub fn devices(&self) -> Result<Vec<Device>, Error> {
        document::inventory(&self.load()?.doc)
    }

    pub fn plan_change(
        &self,
        device: &str,
        control: &ControlId,
        action: Action,
    ) -> Result<Plan, Error> {
        let row = self.load()?;
        let (device_name, before) = document::inventory(&row.doc)?
            .into_iter()
            .find(|d| d.id == device)
            .and_then(|d| {
                d.controls
                    .into_iter()
                    .find(|c| c.id == *control)
                    .map(|c| (d.name, c.assignment))
            })
            .ok_or(Error::UnknownControl)?;
        let (_, original) = document::assignment(&row.doc, control)?;
        let (replacement, after) = document::replacement(&row.doc, control, original, action)?;
        let arm = control
            .arm
            .as_ref()
            .map(|arm| format!(" / {arm}"))
            .unwrap_or_default();
        let target = format!(
            "{device_name} / {} / {}{arm}",
            control.profile, control.slot
        );
        let diff = format!("{target}: {before} -> {after}");
        Ok(Plan {
            db: self.db.canonicalize()?,
            device: device.into(),
            control: control.clone(),
            original: original.clone(),
            replacement,
            diff,
            reverse_diff: format!("{target}: {after} -> {before}"),
        })
    }

    /// Apply a preview and return the timestamped recovery backup.
    pub fn apply(&self, plan: &Plan) -> Result<PathBuf, Error> {
        let _lock = MUTATION
            .lock()
            .map_err(|_| Error::Process("settings lock poisoned".into()))?;
        if self.db.canonicalize()? != plan.db {
            return Err(Error::WrongDatabase);
        }
        check_plan(&self.load()?.doc, plan)?;
        self.write(
            |row| {
                let index = check_plan(&row.doc, plan)?;
                row.doc[&plan.control.profile]["assignments"][index] = plan.replacement.clone();
                row.bytes = serde_json::to_vec(&row.doc)?;
                Ok(())
            },
            |doc| {
                document::assignment(doc, &plan.control)
                    .is_ok_and(|(_, assignment)| assignment == &plan.replacement)
            },
        )
    }

    /// Restore the document from a recovery backup, backing up the current document first.
    pub fn undo(&self, backup: &Path) -> Result<PathBuf, Error> {
        let _lock = MUTATION
            .lock()
            .map_err(|_| Error::Process("settings lock poisoned".into()))?;
        self.load()?;
        let dir = self.backup_dir()?;
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
            || backup.parent() != Some(&dir)
            || !is_backup(backup)
            || !fs::symlink_metadata(backup).is_ok_and(|m| m.is_file())
        {
            return Err(Error::InvalidBackup);
        }
        let saved = read(&open_read(backup)?)?;
        document::inventory(&saved.doc)?;
        self.write(
            |row| {
                row.bytes.clone_from(&saved.bytes);
                Ok(())
            },
            |doc| doc == &saved.doc,
        )
    }

    fn check_app(&self) -> Result<String, Error> {
        let version = self.agent.app_version()?;
        if version != APP_VERSION {
            return Err(Error::AppVersion(version));
        }
        Ok(version)
    }

    fn load(&self) -> Result<Row, Error> {
        self.check_app()?;
        read(&open_read(&self.db)?)
    }

    fn write(
        &self,
        change: impl FnOnce(&mut Row) -> Result<(), Error>,
        verify: impl FnOnce(&Value) -> bool,
    ) -> Result<PathBuf, Error> {
        self.agent.stop()?;
        let result = (|| {
            self.check_app()?;
            let mut connection =
                Connection::open_with_flags(&self.db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut row = read(&transaction)?;
            change(&mut row)?;
            let backup = self.backup()?;
            let count = transaction.execute(
                "UPDATE data SET file = ?1 WHERE _id = ?2",
                params![row.bytes, row.id],
            )?;
            if count != 1 {
                return Err(Error::Format("settings row disappeared"));
            }
            transaction.commit()?;
            Ok(backup)
        })();
        let restart = self.agent.start();
        let backup = match (result, restart) {
            (Ok(backup), Ok(())) => backup,
            (Ok(backup), Err(cause)) => {
                return Err(Error::AfterWrite {
                    backup,
                    cause: Box::new(cause),
                });
            }
            (Err(operation), Ok(())) => return Err(operation),
            (Err(operation), Err(restart)) => {
                return Err(Error::RestartAfterFailure {
                    operation: Box::new(operation),
                    restart: Box::new(restart),
                });
            }
        };
        let checked = (|| {
            if !verify(&self.load()?.doc) {
                return Err(Error::Verification);
            }
            self.prune_backups(&backup)
        })();
        checked.map_err(|cause| Error::AfterWrite {
            backup: backup.clone(),
            cause: Box::new(cause),
        })?;
        Ok(backup)
    }

    fn backup_dir(&self) -> Result<PathBuf, Error> {
        let db = self.db.canonicalize()?;
        let mut directory = db.file_name().ok_or(Error::InvalidBackup)?.to_os_string();
        directory.push(".loom-backups");
        Ok(db.with_file_name(directory))
    }

    fn backup(&self) -> Result<PathBuf, Error> {
        let dir = self.backup_dir()?;
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(err)
                if err.kind() == std::io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&dir)?.is_dir() => {}
            Err(err) => return Err(err.into()),
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Format("system clock predates Unix epoch"))?
            .as_nanos();
        let temp = tempfile::Builder::new()
            .prefix(".pending-")
            .tempfile_in(&dir)?;
        let name = format!("settings-{stamp:039}.db");
        let path = dir.join(name);
        {
            // A separate read connection sees committed data, including anything in the WAL,
            // while the immediate transaction prevents any other writer from changing it.
            let source = open_read(&self.db)?;
            let mut destination = Connection::open(temp.path())?;
            if !matches!(
                Backup::new(&source, &mut destination)?.step(-1)?,
                StepResult::Done
            ) {
                return Err(Error::Sql(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    None,
                )));
            }
            // Make the persisted backup self-contained even when the source uses WAL mode.
            let mode: String =
                destination
                    .pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))?;
            if mode != "delete" {
                return Err(Error::Format("backup could not leave WAL mode"));
            }
        }
        temp.persist_noclobber(&path).map_err(|err| err.error)?;
        Ok(path)
    }

    fn prune_backups(&self, newest: &Path) -> Result<(), Error> {
        let mut older = Vec::new();
        for entry in fs::read_dir(self.backup_dir()?)? {
            let entry = entry?;
            let path = entry.path();
            if path != newest && is_backup(&path) && entry.file_type()?.is_file() {
                older.push(path);
            }
        }
        older.sort_unstable_by(|a, b| b.cmp(a));
        for path in older.into_iter().skip(self.keep.get() - 1) {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

fn is_backup(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("settings-")?.strip_suffix(".db"))
        .is_some_and(|stamp| stamp.len() == 39 && stamp.bytes().all(|byte| byte.is_ascii_digit()))
}

fn check_plan(doc: &Value, plan: &Plan) -> Result<usize, Error> {
    if !document::inventory(doc)?
        .iter()
        .any(|d| d.id == plan.device && d.controls.iter().any(|c| c.id == plan.control))
    {
        return Err(Error::StalePlan);
    }
    let (index, current) = document::assignment(doc, &plan.control)?;
    if current != &plan.original {
        return Err(Error::StalePlan);
    }
    Ok(index)
}

struct Row {
    id: i64,
    bytes: Vec<u8>,
    doc: Value,
}

fn open_read(path: &Path) -> Result<Connection, Error> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn read(connection: &Connection) -> Result<Row, Error> {
    let mut statement = connection.prepare("SELECT _id, file FROM data LIMIT 2")?;
    let mut rows = statement.query([])?;
    let row = rows.next()?.ok_or(Error::Format("data table is empty"))?;
    let id = row.get(0)?;
    let bytes: Vec<u8> = row.get(1)?;
    if rows.next()?.is_some() {
        return Err(Error::Format("data table has more than one row"));
    }
    let doc = serde_json::from_slice(&bytes)?;
    document::schema(&doc)?;
    Ok(Row { id, bytes, doc })
}
