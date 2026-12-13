#[cfg(windows)]
mod platform;

#[cfg(windows)]
pub(super) use platform::{install, uninstall};

#[cfg(not(windows))]
mod unsupported {
    use std::{error::Error, io};

    pub(crate) fn install(_: bool, _: &mut impl io::Write) -> Result<(), Box<dyn Error>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "install is only supported on Windows",
        )
        .into())
    }

    pub(crate) fn uninstall(_: &mut impl io::Write) -> Result<(), Box<dyn Error>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "uninstall is only supported on Windows",
        )
        .into())
    }
}

#[cfg(not(windows))]
pub(super) use unsupported::{install, uninstall};

#[cfg(any(windows, test))]
use std::{
    error::Error,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[cfg(any(windows, test))]
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[cfg(any(windows, test))]
const CLIENT: &str = "loomc.exe";

#[cfg(any(windows, test))]
struct InstallPaths {
    dir: PathBuf,
    executable: PathBuf,
    client: PathBuf,
    shortcut: PathBuf,
}

#[cfg(any(windows, test))]
struct Shortcut<'a> {
    target: &'a Path,
    working_dir: &'a Path,
    icon: (&'a Path, i32),
    description: &'static str,
}

#[cfg(any(windows, test))]
impl InstallPaths {
    fn new(local: &Path, roaming: &Path) -> Self {
        let dir = local.join("Programs").join("loomwm");
        Self {
            executable: dir.join("loomwm.exe"),
            client: dir.join(CLIENT),
            dir,
            shortcut: roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("loomwm.lnk"),
        }
    }

    fn shortcut_fields(&self) -> Shortcut<'_> {
        Shortcut {
            target: &self.executable,
            working_dir: &self.dir,
            icon: (&self.executable, 0),
            description: "loomwm — scrolling tiling window manager",
        }
    }
}

#[cfg(any(windows, test))]
trait InstallActions {
    fn client_exists(&self, source: &Path) -> io::Result<bool>;
    fn replace_executable(&self, source: &Path, destination: &Path) -> Result<Option<PathBuf>>;
    fn shortcut(&self, paths: &InstallPaths) -> Result<()>;
    fn autostart(&self, executable: &Path) -> Result<String>;
}

#[cfg(any(windows, test))]
fn install_steps(
    actions: &impl InstallActions,
    paths: &InstallPaths,
    source: &Path,
    already_installed: bool,
    enable_autostart: bool,
    out: &mut impl Write,
) -> Result<()> {
    if already_installed {
        writeln!(
            out,
            "Skipped copying: already running from {}",
            paths.dir.display()
        )?;
    } else {
        let binaries_pending = |error| {
            io::Error::other(format!(
                "{error}; Start Menu shortcut and autostart were not changed"
            ))
        };
        let replace = |source: &Path, destination: &Path| {
            actions
                .replace_executable(source, destination)
                .map_err(|error| {
                    binaries_pending(format!(
                        "could not install {}: {error}",
                        destination.display()
                    ))
                })
        };
        if let Some(old) = replace(source, &paths.executable)? {
            writeln!(
                out,
                "Moved the previous executable to {}; restart loomwm to use the update.",
                old.display()
            )?;
        }
        writeln!(out, "Installed {}", paths.executable.display())?;
        let client = source.with_file_name(CLIENT);
        if actions.client_exists(&client).map_err(|error| {
            binaries_pending(format!("could not check for {}: {error}", client.display()))
        })? {
            if let Some(old) = replace(&client, &paths.client)? {
                writeln!(out, "Moved the previous {CLIENT} to {}.", old.display())?;
            }
            writeln!(out, "Installed {}", paths.client.display())?;
        } else {
            writeln!(out, "Skipped {CLIENT}: no sibling executable found.")?;
        }
    }

    actions
        .shortcut(paths)
        .map_err(|error| io::Error::other(format!("{error}; autostart was not changed")))?;
    writeln!(
        out,
        "Created Start Menu shortcut: {}",
        paths.shortcut.display()
    )?;
    if enable_autostart {
        let message = actions
            .autostart(&paths.executable)
            .map_err(|error| io::Error::other(format!("could not update autostart: {error}")))?;
        writeln!(out, "{message}")?;
    } else {
        writeln!(out, "Skipped autostart: existing registration unchanged.")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        client_cannot_move: bool,
        completed: RefCell<Vec<&'static str>>,
    }

    impl InstallActions for Fake {
        fn client_exists(&self, _: &Path) -> io::Result<bool> {
            Ok(true)
        }

        fn replace_executable(&self, _: &Path, destination: &Path) -> Result<Option<PathBuf>> {
            if destination.ends_with(CLIENT) {
                if self.client_cannot_move {
                    return Err(io::Error::other("client is locked").into());
                }
                self.completed.borrow_mut().push("loomc");
                Ok(Some(destination.with_file_name("loomc.old-1.exe")))
            } else {
                self.completed.borrow_mut().push("loomwm");
                Ok(None)
            }
        }

        fn shortcut(&self, _: &InstallPaths) -> Result<()> {
            self.completed.borrow_mut().push("shortcut");
            Ok(())
        }

        fn autostart(&self, _: &Path) -> Result<String> {
            self.completed.borrow_mut().push("autostart");
            Ok("loomwm autostart enabled".into())
        }
    }

    #[test]
    fn install_reports_a_displaced_client_and_finishes() {
        let actions = Fake::default();
        let paths = InstallPaths::new(Path::new("Local"), Path::new("Roaming"));
        let mut out = Vec::new();
        install_steps(
            &actions,
            &paths,
            Path::new("download/loomwm.exe"),
            false,
            true,
            &mut out,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!(
                "Installed {}\nMoved the previous loomc.exe to {}.\nInstalled {}\nCreated Start Menu shortcut: {}\nloomwm autostart enabled\n",
                paths.executable.display(),
                paths.client.with_file_name("loomc.old-1.exe").display(),
                paths.client.display(),
                paths.shortcut.display()
            )
        );
        assert_eq!(
            *actions.completed.borrow(),
            ["loomwm", "loomc", "shortcut", "autostart"]
        );
    }

    #[test]
    fn install_reports_a_partial_update_if_the_client_cannot_be_displaced() {
        let actions = Fake {
            client_cannot_move: true,
            ..Fake::default()
        };
        let paths = InstallPaths::new(Path::new("Local"), Path::new("Roaming"));
        let mut out = Vec::new();
        let error = install_steps(
            &actions,
            &paths,
            Path::new("download/loomwm.exe"),
            false,
            true,
            &mut out,
        )
        .unwrap_err();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("Installed {}\n", paths.executable.display())
        );
        assert_eq!(
            error.to_string(),
            format!(
                "could not install {}: client is locked; Start Menu shortcut and autostart were not changed",
                paths.client.display()
            )
        );
        assert_eq!(*actions.completed.borrow(), ["loomwm"]);
    }

    #[test]
    fn reinstall_from_the_install_directory_can_leave_autostart_alone() {
        let actions = Fake::default();
        let paths = InstallPaths::new(Path::new("Local"), Path::new("Roaming"));
        let mut out = Vec::new();
        install_steps(&actions, &paths, &paths.executable, true, false, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!(
                "Skipped copying: already running from {}\nCreated Start Menu shortcut: {}\nSkipped autostart: existing registration unchanged.\n",
                paths.dir.display(),
                paths.shortcut.display()
            )
        );
        assert_eq!(*actions.completed.borrow(), ["shortcut"]);
    }

    #[test]
    fn installs_binaries_under_local_programs_and_the_shortcut_under_roaming() {
        let paths = InstallPaths::new(Path::new("Local User"), Path::new("Roaming User"));
        assert_eq!(paths.dir, Path::new("Local User/Programs/loomwm"));
        assert_eq!(
            paths.executable,
            Path::new("Local User/Programs/loomwm/loomwm.exe")
        );
        assert_eq!(
            paths.client,
            Path::new("Local User/Programs/loomwm/loomc.exe")
        );
        assert_eq!(
            paths.shortcut,
            Path::new("Roaming User/Microsoft/Windows/Start Menu/Programs/loomwm.lnk")
        );
    }

    #[test]
    fn start_menu_shortcut_launches_the_installed_exe_with_its_own_icon_and_directory() {
        let paths = InstallPaths::new(Path::new("José Local"), Path::new("Roaming User"));
        let shortcut = paths.shortcut_fields();
        let executable = Path::new("José Local/Programs/loomwm/loomwm.exe");
        assert_eq!(shortcut.target, executable);
        assert_eq!(
            shortcut.working_dir,
            Path::new("José Local/Programs/loomwm")
        );
        assert_eq!(shortcut.icon, (executable, 0));
        assert_eq!(
            shortcut.description,
            "loomwm — scrolling tiling window manager"
        );
    }
}
