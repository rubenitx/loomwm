use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, HANDLE, HWND, LPARAM, WAIT_OBJECT_0,
    WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use crate::{Agent, Error, Settings, shutdown::stop_agent};

const APP: &str = "logioptionsplus.exe";
const AGENT: &str = "logioptionsplus_agent.exe";

pub struct WindowsAgent {
    app: PathBuf,
    agent: PathBuf,
    db: PathBuf,
}

impl WindowsAgent {
    /// Locate Options+ and the current user's settings without launching anything.
    pub fn detect() -> Result<Option<Self>, Error> {
        let db = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| Error::Process("LOCALAPPDATA is not available".into()))?;
        let db = PathBuf::from(db)
            .join("LogiOptionsPlus")
            .join("settings.db");
        for var in ["ProgramW6432", "ProgramFiles"] {
            let Some(root) = std::env::var_os(var) else {
                continue;
            };
            let directory = PathBuf::from(root).join("LogiOptionsPlus");
            let app = directory.join(APP);
            let agent = directory.join(AGENT);
            if app.is_file() && agent.is_file() {
                return Ok(Some(Self {
                    app: app.canonicalize()?,
                    agent: agent.canonicalize()?,
                    db,
                }));
            }
        }
        Ok(None)
    }

    pub fn settings(&self) -> Settings<'_> {
        Settings::new(self.db.clone(), self)
    }

    fn running_agent(&self, access: PROCESS_ACCESS_RIGHTS) -> Result<Option<OwnedHandle>, Error> {
        // SAFETY: snapshot creation uses no borrowed buffers; OwnedHandle closes it.
        let snapshot = OwnedHandle(
            unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(process_error)?,
        );
        // SAFETY: this reads the ID of the current process without arguments.
        let current_session = session(unsafe { GetCurrentProcessId() }).map_err(process_error)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: `entry` has the required size and remains valid for each call.
        let mut result = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        let mut found = None;
        loop {
            if let Err(err) = result {
                if err.code() == ERROR_NO_MORE_FILES.to_hresult() {
                    return Ok(found);
                }
                return Err(process_error(err));
            }
            let len = entry
                .szExeFile
                .iter()
                .position(|&x| x == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(AGENT)
                && let Some(process) =
                    self.match_process(entry.th32ProcessID, current_session, access)?
            {
                if found.is_some() {
                    return Err(Error::Process(
                        "multiple Options+ agents in this session".into(),
                    ));
                }
                found = Some(process);
            }
            // SAFETY: same initialized entry and live snapshot as Process32FirstW.
            result = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
    }

    fn match_process(
        &self,
        pid: u32,
        current_session: u32,
        access: PROCESS_ACCESS_RIGHTS,
    ) -> Result<Option<OwnedHandle>, Error> {
        match session(pid) {
            Ok(s) if s != current_session => return Ok(None),
            Err(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(None),
            Err(err) => return Err(process_error(err)),
            Ok(_) => {}
        }
        // SAFETY: only the returned process handle is used for later identity checks and termination.
        let handle =
            match unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                Ok(handle) => OwnedHandle(handle),
                Err(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(None),
                Err(err) => return Err(process_error(err)),
            };
        if session(pid).map_err(process_error)? != current_session {
            return Ok(None);
        }
        let mut path = vec![0u16; 32768];
        let mut size = path.len() as u32;
        // SAFETY: the live process handle and writable path buffer match the supplied capacity.
        unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_FORMAT(0),
                PWSTR(path.as_mut_ptr()),
                &mut size,
            )
        }
        .map_err(process_error)?;
        let actual = PathBuf::from(OsString::from_wide(&path[..size as usize])).canonicalize()?;
        if actual != self.agent {
            return Err(Error::Process(
                "agent path does not match the detected installation".into(),
            ));
        }
        Ok(Some(handle))
    }
}

impl Agent for WindowsAgent {
    fn app_version(&self) -> Result<String, Error> {
        product_version(&self.app)
    }

    fn stop(&self) -> Result<(), Error> {
        if let Some(process) = self.running_agent(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)? {
            stop_agent(
                || request_close(process.0),
                |timeout| agent_exited(process.0, timeout),
                // SAFETY: the verified agent handle has termination rights.
                || unsafe { TerminateProcess(process.0, 0) }.map_err(process_error),
            )?;
        }
        if self.running_agent(PROCESS_ACCESS_RIGHTS(0))?.is_some() {
            return Err(Error::Process(
                "agent restarted before settings could be written".into(),
            ));
        }
        Ok(())
    }

    fn start(&self) -> Result<(), Error> {
        if self.running_agent(PROCESS_ACCESS_RIGHTS(0))?.is_none() {
            use std::os::windows::process::CommandExt;
            let mut child = Command::new(&self.agent)
                .current_dir(
                    self.agent
                        .parent()
                        .expect("canonical executable has a parent"),
                )
                // The agent is long-lived and logs to stdout: never let it inherit our
                // handles, or it writes into an MCP stdio stream and keeps the pipe open.
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                // Detached and in its own group, so it outlives loomc and ignores its Ctrl+C.
                .creation_flags(0x0000_0008 | 0x0000_0200)
                .spawn()?;
            use std::os::windows::io::AsRawHandle;
            // SAFETY: the child owns the process handle for the duration of this bounded wait.
            let wait = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 300) };
            if wait == WAIT_OBJECT_0 {
                let _ = child.try_wait()?;
                if self.running_agent(PROCESS_ACCESS_RIGHTS(0))?.is_none() {
                    return Err(Error::Process("restarted agent exited immediately".into()));
                }
            } else if wait != WAIT_TIMEOUT {
                return Err(process_error(windows::core::Error::from_thread()));
            }
        }
        Ok(())
    }
}

fn agent_exited(process: HANDLE, timeout: u32) -> Result<bool, Error> {
    // SAFETY: the calling WindowsAgent retains the synchronized process handle.
    match unsafe { WaitForSingleObject(process, timeout) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(process_error(windows::core::Error::from_thread())),
    }
}

fn request_close(process: HANDLE) -> bool {
    struct Target {
        process: HANDLE,
        pid: u32,
        posted: bool,
    }

    unsafe extern "system" fn close(window: HWND, context: LPARAM) -> BOOL {
        // SAFETY: EnumWindows runs synchronously with a pointer to a live Target.
        let target = unsafe { &mut *(context.0 as *mut Target) };
        let mut pid = 0;
        // SAFETY: Win32 writes a single process ID into the initialized out parameter.
        if unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) } != 0
            && pid == target.pid
            && matches!(agent_exited(target.process, 0), Ok(false))
        {
            // SAFETY: WM_CLOSE carries no pointers and targets a window of the verified agent.
            target.posted |=
                unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
        }
        BOOL::from(true)
    }

    // SAFETY: the handle identifies the verified agent and has query rights.
    let pid = unsafe { GetProcessId(process) };
    if pid == 0 {
        return false;
    }
    let mut target = Target {
        process,
        pid,
        posted: false,
    };
    // SAFETY: the callback borrows the target only during this synchronous call.
    let _ = unsafe { EnumWindows(Some(close), LPARAM(&raw mut target as isize)) };
    target.posted
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: all OwnedHandle values originate from successful Win32 open calls.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn session(pid: u32) -> windows::core::Result<u32> {
    let mut id = 0;
    // SAFETY: Win32 writes a single session ID into the initialized out parameter.
    unsafe { ProcessIdToSessionId(pid, &mut id) }?;
    Ok(id)
}

fn process_error(err: windows::core::Error) -> Error {
    Error::Process(err.to_string())
}

fn product_version(path: &Path) -> Result<String, Error> {
    let filename: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let filename = PCWSTR(filename.as_ptr());
    // SAFETY: filename is a live NUL-terminated UTF-16 string.
    let size = unsafe { GetFileVersionInfoSizeW(filename, None) };
    if size == 0 {
        return Err(Error::AppVersion(
            "ProductVersion resource unavailable".into(),
        ));
    }
    // Use aligned storage because VerQueryValueW returns pointers into this buffer.
    let mut data = vec![0u32; (size as usize).div_ceil(4)];
    let block = data.as_mut_ptr().cast::<c_void>();
    // SAFETY: allocated capacity is at least `size` and the filename remains valid.
    unsafe { GetFileVersionInfoW(filename, None, size, block) }.map_err(process_error)?;
    let mut ptr = std::ptr::null_mut();
    let mut len = 0;
    // SAFETY: the version block was filled by GetFileVersionInfoW and both out pointers are writable.
    if unsafe { VerQueryValueW(block, w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len) }
        .as_bool()
        && !ptr.is_null()
        && len >= 4
    {
        // SAFETY: a successful query points to `len` valid bytes containing language/codepage pairs.
        let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize) };
        for pair in bytes.as_chunks::<4>().0 {
            let lang = u16::from_le_bytes([pair[0], pair[1]]);
            let page = u16::from_le_bytes([pair[2], pair[3]]);
            let query: Vec<u16> = format!("\\StringFileInfo\\{lang:04x}{page:04x}\\ProductVersion")
                .encode_utf16()
                .chain([0])
                .collect();
            let mut version = std::ptr::null_mut();
            let mut units = 0;
            // SAFETY: the query is NUL-terminated and the version block is still alive.
            if unsafe { VerQueryValueW(block, PCWSTR(query.as_ptr()), &mut version, &mut units) }
                .as_bool()
                && !version.is_null()
                && units != 0
            {
                // SAFETY: on success the API reports a UTF-16 buffer with `units` code units.
                let utf16 =
                    unsafe { std::slice::from_raw_parts(version.cast::<u16>(), units as usize) };
                let text = String::from_utf16_lossy(utf16)
                    .trim_matches('\0')
                    .trim()
                    .to_owned();
                if !text.is_empty()
                    && text
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b'.')
                {
                    return Ok(text);
                }
            }
        }
    }
    Err(Error::AppVersion(
        "ProductVersion resource unavailable or unrecognized".into(),
    ))
}
