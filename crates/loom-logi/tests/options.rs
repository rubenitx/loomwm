use std::cell::{Cell, RefCell};
use std::num::NonZeroUsize;
use std::path::PathBuf;

use loom_logi::{Action, Agent, ControlId, ControlKind, DeviceKind, Error, Settings, SystemAction};
use rusqlite::Connection;
use serde_json::{Value, json};

const APP: &str = "3.0.1033036";
const SAMPLE: &str = include_str!("fixtures/schema26.json");
const MOUSE: &str = "mx-master-3s-2b034";
const KEYPAD: &str = "cc-keys-8c354";

type AgentHook = Box<dyn FnOnce() -> Result<(), Error>>;

struct FakeAgent {
    on_stop: RefCell<Option<AgentHook>>,
    on_start: RefCell<Option<AgentHook>>,
    version: Cell<&'static str>,
    running: Cell<bool>,
    events: RefCell<Vec<&'static str>>,
}

impl Agent for FakeAgent {
    fn app_version(&self) -> Result<String, Error> {
        Ok(self.version.get().into())
    }

    fn stop(&self) -> Result<(), Error> {
        assert!(self.running.replace(false));
        self.events.borrow_mut().push("stop");
        self.on_stop.take().map_or(Ok(()), |hook| hook())
    }

    fn start(&self) -> Result<(), Error> {
        assert!(!self.running.get());
        self.events.borrow_mut().push("start");
        self.on_start.take().map_or(Ok(()), |hook| hook())?;
        self.running.set(true);
        Ok(())
    }
}

struct Fixture {
    directory: tempfile::TempDir,
    agent: FakeAgent,
}

impl Fixture {
    fn new(change: impl FnOnce(&mut Value)) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Connection::open(directory.path().join("settings.db")).unwrap();
        db.execute_batch("CREATE TABLE data(_id INTEGER PRIMARY KEY,_date_created datetime default current_timestamp,file BLOB NOT NULL); CREATE TABLE snapshots(_id INTEGER PRIMARY KEY,_date_created datetime default current_timestamp,uuid TEXT NOT NULL,label TEXT NOT NULL,file BLOB NOT NULL);").unwrap();
        let mut document = serde_json::from_str(SAMPLE).unwrap();
        change(&mut document);
        db.execute(
            "INSERT INTO data(file) VALUES (?1)",
            [serde_json::to_vec(&document).unwrap()],
        )
        .unwrap();
        Self {
            directory,
            agent: FakeAgent {
                on_stop: RefCell::new(None),
                on_start: RefCell::new(None),
                version: Cell::new(APP),
                running: Cell::new(true),
                events: RefCell::new(Vec::new()),
            },
        }
    }

    fn db(&self) -> PathBuf {
        self.directory.path().join("settings.db")
    }

    fn settings(&self) -> Settings<'_> {
        Settings::new(self.db(), &self.agent)
    }
}

#[test]
fn inventory_uses_explicit_slots_and_the_selected_gesture_branch() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let versions = settings.versions().unwrap();
    assert_eq!((versions.app.as_str(), versions.schema), (APP, 26));
    let devices = settings.devices().unwrap();
    assert_eq!(devices.len(), 2);
    let mouse = devices.iter().find(|d| d.id == MOUSE).unwrap();
    assert_eq!(
        (mouse.name.as_str(), mouse.model_id.as_str(), mouse.kind),
        ("MX Master 3S", "2b034_ext3", DeviceKind::Mouse)
    );
    assert_eq!(mouse.controls.len(), 11);
    assert!(mouse.controls.iter().any(|c| c.kind == ControlKind::Gesture
        && c.id.arm.as_deref() == Some("down")
        && c.assignment == "Minimize window"));
    assert!(
        mouse
            .controls
            .iter()
            .any(|c| c.kind == ControlKind::ThumbWheel
                && c.id.arm.as_deref() == Some("right")
                && c.assignment == "Left Ctrl + Left Alt + Left Shift + F10")
    );
    let keypad = devices.iter().find(|d| d.id == KEYPAD).unwrap();
    assert_eq!(
        (keypad.name.as_str(), keypad.model_id.as_str(), keypad.kind),
        (
            "MX Creative Console Keypad",
            "8c354_ext2",
            DeviceKind::Keypad
        )
    );
    assert!(keypad.controls.is_empty());
}

#[test]
fn preview_apply_undo_and_reject_a_stale_plan() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let db_before = std::fs::read(fixture.db()).unwrap();
    let before = settings.devices().unwrap();
    let mouse = before.iter().find(|d| d.id == MOUSE).unwrap();
    let back = &mouse
        .controls
        .iter()
        .find(|c| c.id.slot.ends_with("_c83"))
        .unwrap()
        .id;
    let plan = settings
        .plan_change(MOUSE, back, Action::System(SystemAction::Copy))
        .unwrap();
    let preview = format!(
        "MX Master 3S / {} / mx-master-3s-2b034_c83: Back -> Copy",
        back.profile
    );
    assert_eq!(plan.diff(), preview);
    assert_eq!(std::fs::read(fixture.db()).unwrap(), db_before);
    assert!(fixture.agent.events.borrow().is_empty());

    let backup = settings.apply(&plan).unwrap();
    assert!(backup.is_file());
    let mut expected = before.clone();
    expected
        .iter_mut()
        .find(|d| d.id == MOUSE)
        .unwrap()
        .controls
        .iter_mut()
        .find(|c| c.id == *back)
        .unwrap()
        .assignment = "Copy".into();
    assert_eq!(settings.devices().unwrap(), expected);
    let after_apply = std::fs::read(fixture.db()).unwrap();
    assert!(matches!(settings.apply(&plan), Err(Error::StalePlan)));
    assert_eq!(std::fs::read(fixture.db()).unwrap(), after_apply);
    assert_eq!(*fixture.agent.events.borrow(), ["stop", "start"]);

    settings.undo(&backup).unwrap();
    assert_eq!(settings.devices().unwrap(), before);
    assert_eq!(
        *fixture.agent.events.borrow(),
        ["stop", "start", "stop", "start"]
    );
}

#[test]
fn reverse_assignment_preserves_other_assignments_and_refuses_a_stale_target() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let before = settings.devices().unwrap();
    let mouse = before.iter().find(|d| d.id == MOUSE).unwrap();
    let back = &mouse
        .controls
        .iter()
        .find(|c| c.id.slot.ends_with("_c83"))
        .unwrap()
        .id;
    let forward = &mouse
        .controls
        .iter()
        .find(|c| c.id.slot.ends_with("_c86"))
        .unwrap()
        .id;
    let plan = settings
        .plan_change(MOUSE, back, Action::System(SystemAction::Copy))
        .unwrap();
    settings.apply(&plan).unwrap();
    let reverse = plan.reverse();
    let other = settings
        .plan_change(MOUSE, forward, Action::System(SystemAction::Paste))
        .unwrap();
    settings.apply(&other).unwrap();
    assert_eq!(
        reverse.diff(),
        format!(
            "MX Master 3S / {} / {}: Copy -> Back",
            back.profile, back.slot
        )
    );
    settings.apply(&reverse).unwrap();

    let mut expected = before.clone();
    expected
        .iter_mut()
        .find(|d| d.id == MOUSE)
        .unwrap()
        .controls
        .iter_mut()
        .find(|c| c.id == *forward)
        .unwrap()
        .assignment = "Paste".into();
    assert_eq!(settings.devices().unwrap(), expected);
    let unchanged = std::fs::read(fixture.db()).unwrap();
    assert!(matches!(settings.apply(&reverse), Err(Error::StalePlan)));
    assert_eq!(std::fs::read(fixture.db()).unwrap(), unchanged);
    assert_eq!(
        *fixture.agent.events.borrow(),
        ["stop", "start", "stop", "start", "stop", "start"]
    );
}

#[test]
fn app_and_schema_refusals_do_not_stop_the_agent_or_write() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let inventory = settings.devices().unwrap();
    let mouse = inventory.iter().find(|d| d.id == MOUSE).unwrap();
    let control = mouse
        .controls
        .iter()
        .find(|c| c.id.slot.ends_with("_c82"))
        .unwrap();
    let plan = settings
        .plan_change(MOUSE, &control.id, Action::System(SystemAction::Paste))
        .unwrap();
    let before = std::fs::read(fixture.db()).unwrap();
    fixture.agent.version.set("3.1.0");
    assert_eq!(
        settings.apply(&plan).unwrap_err().to_string(),
        "unsupported Logi Options+ app version: 3.1.0 (expected 3.0.1033036)"
    );
    assert!(fixture.agent.events.borrow().is_empty());
    assert_eq!(std::fs::read(fixture.db()).unwrap(), before);
    assert_eq!(
        std::fs::read_dir(fixture.directory.path()).unwrap().count(),
        1
    );

    let fixture = Fixture::new(|doc| doc["schema_version"] = json!(27));
    let before = std::fs::read(fixture.db()).unwrap();
    assert_eq!(
        fixture.settings().devices().unwrap_err().to_string(),
        "unsupported Logi Options+ schema version: 27 (expected 26)"
    );
    assert!(fixture.agent.events.borrow().is_empty());
    assert_eq!(std::fs::read(fixture.db()).unwrap(), before);
    assert_eq!(
        std::fs::read_dir(fixture.directory.path()).unwrap().count(),
        1
    );
}

#[test]
fn a_chord_updates_one_direction_and_preserves_its_adapter_and_siblings() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let mut expected = settings.devices().unwrap();
    let control = expected
        .iter_mut()
        .find(|d| d.id == MOUSE)
        .unwrap()
        .controls
        .iter_mut()
        .find(|c| c.kind == ControlKind::ThumbWheel && c.id.arm.as_deref() == Some("left"))
        .unwrap();
    let plan = settings
        .plan_change(
            MOUSE,
            &control.id,
            Action::Keystroke {
                hid: 4,
                modifiers: vec![224],
            },
        )
        .unwrap();
    control.assignment = "Left Ctrl + A".into();
    settings.apply(&plan).unwrap();
    assert_eq!(settings.devices().unwrap(), expected);
}

#[test]
fn keypad_slots_and_noop_templates_are_reused_only_when_present() {
    let fixture = Fixture::new(|doc| {
        let profile = doc["profile_keys"][0].as_str().unwrap().to_owned();
        let assignments = doc[profile]["assignments"].as_array_mut().unwrap();
        let mut key = assignments[2].clone();
        key["slotId"] = json!(format!("{KEYPAD}_fixture_key"));
        assignments.push(key);
        // Synthetic placeholder for a no-op preset exported by the application.
        assignments.push(json!({"slotId":"radial-menu-virtual-device-10000000_fixture", "tags":["UI_PAGE_BUTTONS"], "cardId":"fixture_noop", "card":{"id":"fixture_noop", "name":"ASSIGNMENT_NAME_DO_NOTHING", "attribute":"MACRO_PLAYBACK"}}));
    });
    let settings = fixture.settings();
    let mut expected = settings.devices().unwrap();
    let key = &mut expected
        .iter_mut()
        .find(|d| d.id == KEYPAD)
        .unwrap()
        .controls[0];
    assert_eq!(key.kind, ControlKind::Key);
    let noop = settings
        .plan_change(KEYPAD, &key.id, Action::DoNothing)
        .unwrap();
    settings.apply(&noop).unwrap();
    key.assignment = "Do nothing".into();
    assert_eq!(settings.devices().unwrap(), expected);

    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let before = settings.devices().unwrap();
    let mouse = before.iter().find(|d| d.id == MOUSE).unwrap();
    assert!(matches!(
        settings.plan_change(MOUSE, &mouse.controls[0].id, Action::DoNothing),
        Err(Error::NoActionTemplate)
    ));
    assert_eq!(settings.devices().unwrap(), before);
    assert!(fixture.agent.events.borrow().is_empty());
}

#[test]
fn a_wal_backup_restores_the_latest_committed_assignment_and_rotates() {
    let fixture = Fixture::new(|_| {});
    let writer = Connection::open(fixture.db()).unwrap();
    writer
        .execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;")
        .unwrap();
    let mut latest: Value = serde_json::from_str(SAMPLE).unwrap();
    let profile = latest["profile_keys"][0].as_str().unwrap().to_owned();
    let assignments = latest[profile]["assignments"].as_array_mut().unwrap();
    assignments[3]["card"] = assignments[4]["card"].clone();
    assignments[3]["cardId"] = assignments[4]["cardId"].clone();
    writer
        .execute(
            "UPDATE data SET file = ?1",
            [serde_json::to_vec(&latest).unwrap()],
        )
        .unwrap();

    let settings = fixture
        .settings()
        .with_backup_limit(NonZeroUsize::new(1).unwrap());
    let before = settings.devices().unwrap();
    let button = before
        .iter()
        .find(|d| d.id == MOUSE)
        .unwrap()
        .controls
        .iter()
        .find(|c| c.id.slot.ends_with("_c83"))
        .unwrap();
    assert_eq!(button.assignment, "Forward");
    let plan = settings
        .plan_change(MOUSE, &button.id, Action::System(SystemAction::Copy))
        .unwrap();
    let undo = settings.apply(&plan).unwrap();
    let redo = settings.undo(&undo).unwrap();
    assert_eq!(settings.devices().unwrap(), before);
    assert!(!undo.exists());
    assert!(redo.is_file());
    assert_eq!(
        std::fs::read_dir(redo.parent().unwrap()).unwrap().count(),
        1
    );
    assert_eq!(
        *fixture.agent.events.borrow(),
        ["stop", "start", "stop", "start"]
    );
}

fn back_control(settings: &Settings<'_>) -> ControlId {
    settings
        .devices()
        .unwrap()
        .into_iter()
        .find(|d| d.id == MOUSE)
        .unwrap()
        .controls
        .into_iter()
        .find(|c| c.id.slot.ends_with("_c83"))
        .unwrap()
        .id
}

#[test]
fn post_write_failures_preserve_a_recovery_backup() {
    for fail_restart in [false, true] {
        let fixture = Fixture::new(|_| {});
        let settings = fixture.settings();
        let db = fixture.db();
        let original = settings.devices().unwrap();
        let plan = settings
            .plan_change(
                MOUSE,
                &back_control(&settings),
                Action::System(SystemAction::Copy),
            )
            .unwrap();
        *fixture.agent.on_start.borrow_mut() = Some(Box::new(move || {
            if fail_restart {
                return Err(Error::Process("simulated start failure".into()));
            }
            // Simulate the agent rewriting its cached document when it restarts.
            Connection::open(db)
                .unwrap()
                .execute("UPDATE data SET file = ?1", [SAMPLE.as_bytes()])
                .unwrap();
            Ok(())
        }));
        let Error::AfterWrite { backup, cause } = settings.apply(&plan).unwrap_err() else {
            panic!("post-write failure must report a recovery backup");
        };
        assert_eq!(*fixture.agent.events.borrow(), ["stop", "start"]);
        assert_eq!(fixture.agent.running.get(), !fail_restart);
        assert!(backup.is_file());
        assert_eq!(
            std::fs::read_dir(backup.parent().unwrap()).unwrap().count(),
            1
        );
        if fail_restart {
            assert!(
                matches!(*cause, Error::Process(ref error) if error == "simulated start failure")
            );
            assert_ne!(settings.devices().unwrap(), original);
            fixture.agent.start().unwrap();
        } else {
            assert!(matches!(*cause, Error::Verification));
            assert_eq!(settings.devices().unwrap(), original);
        }
        settings.undo(&backup).unwrap();
        assert_eq!(settings.devices().unwrap(), original);
    }
}

#[test]
fn a_mid_write_error_rolls_back_and_restarts_the_agent() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let db = fixture.db();
    let plan = settings
        .plan_change(
            MOUSE,
            &back_control(&settings),
            Action::System(SystemAction::Copy),
        )
        .unwrap();
    let original = settings.devices().unwrap();
    *fixture.agent.on_stop.borrow_mut() = Some(Box::new(move || {
        Connection::open(db).unwrap().execute_batch(
            "CREATE TRIGGER reject_update BEFORE UPDATE ON data BEGIN SELECT RAISE(ABORT, 'simulated update failure'); END;"
        ).unwrap();
        Ok(())
    }));
    assert_eq!(
        settings.apply(&plan).unwrap_err().to_string(),
        "SQLite operation failed: simulated update failure"
    );
    assert_eq!(settings.devices().unwrap(), original);
    assert_eq!(*fixture.agent.events.borrow(), ["stop", "start"]);
    assert!(fixture.agent.running.get());
}

#[test]
fn undo_rejects_wrong_directory_bad_name_and_non_backup_contents() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let plan = settings
        .plan_change(
            MOUSE,
            &back_control(&settings),
            Action::System(SystemAction::Copy),
        )
        .unwrap();
    let backup = settings.apply(&plan).unwrap();
    let name = backup.file_name().unwrap();
    let backup_dir = backup.parent().unwrap();
    let wrong_dir = fixture.directory.path().join(name);
    let bad_name = backup_dir.join("settings-invalid.db");
    let not_backup = backup_dir.join(format!("settings-{:039}.db", 0));
    std::fs::copy(&backup, &wrong_dir).unwrap();
    std::fs::copy(&backup, &bad_name).unwrap();
    std::fs::write(&not_backup, "not a database").unwrap();
    let current = std::fs::read(fixture.db()).unwrap();
    for invalid in [wrong_dir, bad_name] {
        assert!(matches!(settings.undo(&invalid), Err(Error::InvalidBackup)));
    }
    assert!(matches!(settings.undo(&not_backup), Err(Error::Sql(_))));
    assert_eq!(std::fs::read(fixture.db()).unwrap(), current);
    assert_eq!(std::fs::read_dir(backup_dir).unwrap().count(), 3);
    assert_eq!(*fixture.agent.events.borrow(), ["stop", "start"]);
}

#[test]
fn invalid_keystrokes_and_unchanged_actions_do_not_write_or_stop_the_agent() {
    let fixture = Fixture::new(|_| {});
    let settings = fixture.settings();
    let control = back_control(&settings);
    let current = std::fs::read(fixture.db()).unwrap();
    for (hid, modifiers) in [
        (0, vec![]),
        (4, vec![223]),
        (4, vec![232]),
        (4, vec![224, 224]),
    ] {
        let error = settings
            .plan_change(MOUSE, &control, Action::Keystroke { hid, modifiers })
            .unwrap_err();
        assert!(matches!(error, Error::InvalidKeystroke));
        assert_eq!(
            error.to_string(),
            "unsupported keyboard usage or modifier combination"
        );
    }
    let error = settings
        .plan_change(MOUSE, &control, Action::System(SystemAction::Back))
        .unwrap_err();
    assert!(matches!(error, Error::Unchanged));
    assert_eq!(
        error.to_string(),
        "the assignment is already set to this action"
    );
    assert_eq!(std::fs::read(fixture.db()).unwrap(), current);
    assert_eq!(
        std::fs::read_dir(fixture.directory.path()).unwrap().count(),
        1
    );
    assert!(fixture.agent.events.borrow().is_empty());
}
