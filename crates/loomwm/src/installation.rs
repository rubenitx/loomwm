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
use std::path::{Path, PathBuf};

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

#[cfg(test)]
mod tests {
    use super::*;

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
