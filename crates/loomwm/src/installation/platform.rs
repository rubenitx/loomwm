use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process,
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_LOCK_VIOLATION,
            ERROR_SHARING_VIOLATION,
        },
        Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile,
        },
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{Interface, PCWSTR},
};

use super::{InstallActions, InstallPaths, Result, Shortcut, install_steps};
use crate::autostart::{self, Action};

fn paths() -> io::Result<InstallPaths> {
    fn root(name: &str) -> io::Result<PathBuf> {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other(format!("{name} must be an absolute path")))
    }
    Ok(InstallPaths::new(&root("LOCALAPPDATA")?, &root("APPDATA")?))
}

pub(crate) fn install(enable_autostart: bool, out: &mut impl Write) -> Result<()> {
    let paths = paths()?;
    let source = env::current_exe()?;
    let source_dir = source
        .parent()
        .ok_or_else(|| io::Error::other("the running executable has no parent directory"))?;
    fs::create_dir_all(&paths.dir)?;
    let (removed, retained) = clean_old_exes(&paths)?;
    writeln!(
        out,
        "Old executables: {removed} removed, {retained} retained for a later install."
    )?;

    install_steps(
        &Windows,
        &paths,
        &source,
        source_dir.canonicalize()? == paths.dir.canonicalize()?,
        enable_autostart,
        out,
    )
}

struct Windows;

impl InstallActions for Windows {
    fn client_exists(&self, source: &Path) -> io::Result<bool> {
        source.try_exists()
    }

    fn replace_executable(&self, source: &Path, destination: &Path) -> Result<Option<PathBuf>> {
        copy_executable(source, destination)
    }

    fn shortcut(&self, paths: &InstallPaths) -> Result<()> {
        save_shortcut(&paths.shortcut, paths.shortcut_fields())
    }

    fn autostart(&self, executable: &Path) -> Result<String> {
        Ok(autostart::enable_for_install(executable)?)
    }
}

pub(crate) fn uninstall(out: &mut impl Write) -> Result<()> {
    let paths = paths()?;
    writeln!(out, "{}", autostart::run(Action::Disable, None)?)?;
    match fs::remove_file(&paths.shortcut) {
        Ok(()) => writeln!(
            out,
            "Removed Start Menu shortcut: {}",
            paths.shortcut.display()
        )?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            writeln!(out, "No Start Menu shortcut to remove.")?;
        }
        Err(error) => {
            return Err(io::Error::other(format!(
                "could not remove {}: {error}",
                paths.shortcut.display()
            ))
            .into());
        }
    }
    writeln!(out, "Configuration and Insights data were left untouched.")?;
    writeln!(
        out,
        "Binaries were not removed. Quit loomwm, wait for uninstall to exit, then delete {} manually.",
        paths.dir.display()
    )?;
    Ok(())
}

fn backup_prefix(executable: &Path) -> String {
    format!(
        "{}.old-",
        executable.file_stem().unwrap_or_default().to_string_lossy()
    )
}

fn clean_old_exes(paths: &InstallPaths) -> io::Result<(usize, usize)> {
    let prefixes = [
        backup_prefix(&paths.executable),
        backup_prefix(&paths.client),
    ];
    let (mut removed, mut retained) = (0, 0);
    for entry in fs::read_dir(&paths.dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let old_index = name.to_str().and_then(|name| {
            prefixes
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix)?.strip_suffix(".exe"))
        });
        if old_index
            .is_some_and(|index| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
            && entry.file_type()?.is_file()
        {
            match fs::remove_file(entry.path()) {
                Ok(()) => removed += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => retained += 1,
            }
        }
    }
    Ok((removed, retained))
}

fn wide(value: &Path) -> Vec<u16> {
    value.as_os_str().encode_wide().chain([0]).collect()
}

fn move_without_replacing(from: &Path, to: &Path) -> windows::core::Result<()> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both UTF-16 paths are NUL-terminated and live through the call.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
}

fn displace_executable(destination: &Path) -> Result<PathBuf> {
    let prefix = backup_prefix(destination);
    for index in 1..=u32::MAX {
        let old = destination.with_file_name(format!("{prefix}{index}.exe"));
        match move_without_replacing(destination, &old) {
            Ok(()) => return Ok(old),
            Err(error)
                if [ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS]
                    .iter()
                    .any(|code| error.code() == code.to_hresult()) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(io::Error::other("no available backup name").into())
}

fn copy_executable(source: &Path, destination: &Path) -> Result<Option<PathBuf>> {
    let staged = destination.with_extension(format!("install-{}", process::id()));
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)?;
    let copied = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    let result = copied
        .map_err(Into::into)
        .and_then(|()| publish_executable(&staged, destination));
    if result.is_err() {
        let _ = fs::remove_file(&staged);
    }
    result
}

fn publish_executable(staged: &Path, destination: &Path) -> Result<Option<PathBuf>> {
    let error = match fs::rename(staged, destination) {
        Ok(()) => return Ok(None),
        Err(error) => error,
    };
    if ![
        ERROR_ACCESS_DENIED,
        ERROR_SHARING_VIOLATION,
        ERROR_LOCK_VIOLATION,
    ]
    .iter()
    .any(|code| error.raw_os_error() == Some(code.0 as i32))
        || !fs::symlink_metadata(destination).is_ok_and(|info| info.is_file())
    {
        return Err(error.into());
    }
    let old = displace_executable(destination)?;
    if let Err(error) = fs::rename(staged, destination) {
        if let Err(restore) = move_without_replacing(&old, destination) {
            return Err(io::Error::other(format!(
                "{error}; could not restore {}: {restore}",
                old.display()
            ))
            .into());
        }
        return Err(error.into());
    }
    Ok(Some(old))
}

fn save_shortcut(path: &Path, fields: Shortcut<'_>) -> Result<()> {
    let result = (|| -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                // SAFETY: this guard balances successful initialization on this same thread.
                unsafe { CoUninitialize() };
            }
        }

        let target = wide(fields.target);
        let working_dir = wide(fields.working_dir);
        let icon = wide(fields.icon.0);
        let description: Vec<_> = fields.description.encode_utf16().chain([0]).collect();
        let path = wide(path);
        // SAFETY: initialize COM on this thread before creating and using the ShellLink object;
        // the interfaces are released before the apartment, and all strings are NUL-terminated.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(PCWSTR(target.as_ptr()))?;
            link.SetWorkingDirectory(PCWSTR(working_dir.as_ptr()))?;
            link.SetIconLocation(PCWSTR(icon.as_ptr()), fields.icon.1)?;
            link.SetDescription(PCWSTR(description.as_ptr()))?;
            let persist: IPersistFile = link.cast()?;
            persist.Save(PCWSTR(path.as_ptr()), true)?;
        }
        Ok(())
    })();
    result.map_err(|error| {
        io::Error::other(format!("could not create {}: {error}", path.display())).into()
    })
}
