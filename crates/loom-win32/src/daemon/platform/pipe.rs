use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe,
                SetNamedPipeHandleState,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::{PCWSTR, PWSTR},
};

use super::{Listener, Request, Sender, Updates, lock, threads::join_until};
use crate::protocol::{self, PIPE_PATH, Request as IpcRequest};

const POLL: Duration = Duration::from_millis(25);
const MAX_CLIENTS: usize = 32;
const MAX_REQUEST: usize = 64 * 1024;
const MAX_PENDING_UPDATES: usize = 32;
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const CLIENT_JOIN_TIMEOUT: Duration = Duration::from_millis(250);
const SERVER_JOIN_TIMEOUT: Duration = Duration::from_millis(500);

pub(super) struct Server {
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    pub(super) fn start(
        sender: Sender,
        updates: Arc<Mutex<Updates>>,
        stopping: Arc<AtomicBool>,
        reload_path: Option<PathBuf>,
    ) -> windows::core::Result<Self> {
        let stop = Arc::clone(&stopping);
        let (ready, started) = mpsc::sync_channel(0);
        let worker = thread::Builder::new()
            .name("loomwm-ipc".into())
            .spawn(move || {
                let setup = Security::current_user().and_then(|security| {
                    let pipe = make_pipe(&security, true)?;
                    Ok((security, pipe))
                });
                match setup {
                    Ok((security, pipe)) => {
                        if ready.send(Ok(())).is_ok() {
                            accept(
                                &security,
                                pipe,
                                &sender,
                                &updates,
                                &stop,
                                reload_path.map(Arc::new),
                            );
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })
            .map_err(windows::core::Error::from)?;
        let server = Self {
            stopping,
            worker: Some(worker),
        };
        started
            .recv()
            .map_err(|_| windows::core::Error::from(io::Error::other("IPC thread stopped")))??;
        Ok(server)
    }
}

/// Stop serving immediately; close the listening instance without waiting for teardown.
pub(super) fn stop(stopping: &AtomicBool) {
    if !stopping.swap(true, Ordering::AcqRel) {
        // Wake ConnectNamedPipe. A client can connect even before the listener
        // enters that call, so there is no stop/check-to-wait gap.
        super::shutdown_phase("IPC listener wake", || {
            let _ = OpenOptions::new().read(true).write(true).open(PIPE_PATH);
        });
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        stop(&self.stopping);
        if let Some(worker) = self.worker.take() {
            join_until(worker, Instant::now() + SERVER_JOIN_TIMEOUT, "IPC listener");
        }
    }
}

struct Security(HLOCAL);

impl Security {
    fn current_user() -> windows::core::Result<Self> {
        let mut token = HANDLE::default();
        // SAFETY: token receives an owned handle for the current process's token.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
        // SAFETY: token is a newly opened handle and ownership transfers to OwnedHandle.
        let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
        let handle = HANDLE(token.as_raw_handle());
        let mut size = 0;
        // SAFETY: a zero-length query reports the required buffer size without writing token data.
        let probe = unsafe { GetTokenInformation(handle, TokenUser, None, 0, &mut size) };
        if (size as usize) < size_of::<TOKEN_USER>() {
            probe?;
            return Err(io::Error::other("missing process user SID").into());
        }

        let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        let mut sid = PWSTR::null();
        // SAFETY: the aligned buffer holds the TOKEN_USER and its SID until conversion is complete.
        unsafe {
            GetTokenInformation(
                handle,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                size,
                &mut size,
            )?;
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            ConvertSidToStringSidW(user.User.Sid, &mut sid)?;
        }
        let sid_storage = Self(HLOCAL(sid.0.cast()));
        // SAFETY: the conversion on success produced a NUL-terminated string owned by sid_storage.
        let sid = unsafe { sid.to_string() }?;
        drop(sid_storage);
        let sddl: Vec<_> = format!("D:P(A;;GA;;;{sid})")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: sddl is NUL-terminated and descriptor receives a LocalAlloc-owned allocation.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }?;
        Ok(Self(HLOCAL(descriptor.0)))
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: the allocation was returned by a Win32 security conversion and is owned here.
        let _ = unsafe { LocalFree(Some(self.0)) };
    }
}

fn make_pipe(security: &Security, first: bool) -> windows::core::Result<File> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security.0.0,
        bInheritHandle: false.into(),
    };
    let name: Vec<_> = PIPE_PATH.encode_utf16().chain([0]).collect();
    let mut access = PIPE_ACCESS_DUPLEX;
    if first {
        access |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: name is NUL-terminated and attributes references the live security descriptor.
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            access,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_CLIENTS as u32 + 1,
            64 * 1024,
            4096,
            1000,
            Some(&attributes),
        )
    };
    if pipe.is_invalid() {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: the successfully created pipe handle is owned and closed by File.
    Ok(unsafe { File::from_raw_handle(pipe.0) })
}

fn accept(
    security: &Security,
    mut pipe: File,
    sender: &Sender,
    updates: &Arc<Mutex<Updates>>,
    stopping: &Arc<AtomicBool>,
    reload_path: Option<Arc<PathBuf>>,
) {
    let mut clients: Vec<JoinHandle<()>> = Vec::new();
    while !stopping.load(Ordering::Acquire) {
        for client in clients.extract_if(.., |client| client.is_finished()) {
            let _ = client.join();
        }
        if clients.len() == MAX_CLIENTS {
            thread::sleep(POLL);
            continue;
        }

        match connect(&pipe, stopping) {
            Ok(()) if stopping.load(Ordering::Acquire) => break,
            Ok(()) => {
                let next = match make_pipe(security, false) {
                    Ok(next) => next,
                    Err(error) => {
                        log::warn!("IPC listener could not create the next instance: {error}");
                        stopping.store(true, Ordering::Release);
                        break;
                    }
                };
                let pipe = std::mem::replace(&mut pipe, next);
                let sender = sender.clone();
                let updates = Arc::clone(updates);
                let stopping = Arc::clone(stopping);
                let reload_path = reload_path.clone();
                match thread::Builder::new()
                    .name("loomwm-ipc-client".into())
                    .spawn(move || {
                        serve(
                            pipe,
                            &sender,
                            &updates,
                            &stopping,
                            reload_path.as_deref().map(PathBuf::as_path),
                        )
                    }) {
                    Ok(worker) => clients.push(worker),
                    Err(error) => log::warn!("could not start IPC client thread: {error}"),
                }
            }
            Err(error) => {
                log::warn!("IPC listener stopped: {error}");
                stopping.store(true, Ordering::Release);
                break;
            }
        }
    }
    drop(pipe);
    // PIPE_NOWAIT avoids waiting for a peer; acknowledgment and subscription waits
    // poll the stop flag. Share one deadline across all clients.
    let deadline = Instant::now() + CLIENT_JOIN_TIMEOUT;
    for client in clients {
        join_until(client, deadline, "IPC client");
    }
}

fn connect(pipe: &File, stopping: &AtomicBool) -> windows::core::Result<()> {
    let handle = HANDLE(pipe.as_raw_handle());
    // SAFETY: this is a live non-overlapped pipe instance, exclusively owned by the listener.
    loop {
        if stopping.load(Ordering::Acquire) {
            return Ok(());
        }
        match unsafe { ConnectNamedPipe(handle, None) } {
            Ok(()) => break,
            Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => break,
            Err(error) if error.code() == ERROR_NO_DATA.to_hresult() => {
                // The client connected and closed before the listener entered ConnectNamedPipe.
                unsafe { DisconnectNamedPipe(handle) }?;
            }
            Err(error) => return Err(error),
        }
    }
    // Only the accept wait is blocking. Per-client transfers retain bounded shutdown
    // and backpressure even if a peer never reads or sends a complete request.
    unsafe { SetNamedPipeHandleState(handle, Some(&PIPE_NOWAIT), None, None) }
}

const SHUTTING_DOWN: &str = "shutting down";

pub(crate) fn settings_reply() -> io::Result<Vec<u8>> {
    let mut pipe = OpenOptions::new().read(true).write(true).open(PIPE_PATH)?;
    // SAFETY: this is our client handle; PIPE_NOWAIT bounds the probe even if the old daemon stalls.
    unsafe {
        SetNamedPipeHandleState(HANDLE(pipe.as_raw_handle()), Some(&PIPE_NOWAIT), None, None)
    }
    .map_err(|error| io::Error::other(error.to_string()))?;
    pipe.write_all(b"{\"command\":\"settings\"}\n")?;
    let deadline = Instant::now() + Duration::from_millis(300);
    let mut reader = BufReader::new(pipe).take(1024);
    let mut reply = Vec::new();
    loop {
        match reader.read_until(b'\n', &mut reply) {
            Ok(_) if reply.last() == Some(&b'\n') => return Ok(reply),
            Err(error)
                if error.raw_os_error() == Some(ERROR_NO_DATA.0 as i32)
                    && Instant::now() < deadline =>
            {
                thread::sleep(POLL);
            }
            Err(error) => return Err(error),
            Ok(_) => return Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

fn serve(
    pipe: File,
    sender: &Sender,
    updates: &Mutex<Updates>,
    stopping: &AtomicBool,
    reload_path: Option<&Path>,
) {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    while !stopping.load(Ordering::Acquire) {
        let available = (MAX_REQUEST - line.len()) as u64;
        match (&mut reader).take(available).read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if error.raw_os_error() == Some(ERROR_NO_DATA.0 as i32) => {
                if !client_connected(reader.get_ref()) {
                    break;
                }
                thread::sleep(POLL);
                continue;
            }
            Err(_) => break,
        }

        if line.last() != Some(&b'\n') {
            if line.len() == MAX_REQUEST {
                let _ = write_line(
                    reader.get_mut(),
                    protocol::error("request line too long"),
                    stopping,
                );
            }
            break;
        }

        let response = if stopping.load(Ordering::Acquire) {
            protocol::error(SHUTTING_DOWN)
        } else {
            match protocol::parse_request(&line) {
                Ok(IpcRequest::Command(command)) => match accept_command(sender, command, stopping)
                {
                    Ok(()) => protocol::ok(),
                    Err(error) => protocol::error(&error),
                },
                Ok(IpcRequest::State) => {
                    let latest = lock(updates).latest.clone();
                    match latest {
                        Some(update) => protocol::state(&update),
                        None => protocol::error("state is not available"),
                    }
                }
                Ok(IpcRequest::ConfigPath) => {
                    let path = reload_path.and_then(|path| path.canonicalize().ok());
                    serde_json::json!({"ok": true, "path": path.as_deref().and_then(Path::to_str)})
                        .to_string()
                }
                Ok(IpcRequest::Subscribe) => {
                    subscribe(reader.get_mut(), updates, stopping);
                    return;
                }
                Err(error) => protocol::error(&error),
            }
        };
        if write_line(reader.get_mut(), response, stopping).is_err() {
            break;
        }
        line.clear();
    }
}

fn accept_command(
    sender: &Sender,
    command: loom_core::Command,
    stopping: &AtomicBool,
) -> Result<(), String> {
    let is_quit = matches!(command, loom_core::Command::Quit);
    if stopping.load(Ordering::Acquire) {
        return Err(SHUTTING_DOWN.into());
    }
    let (ack, accepted) = mpsc::channel();
    sender
        .post(Request::IpcCommand(command, ack))
        .map_err(|error| {
            if stopping.load(Ordering::Acquire) {
                SHUTTING_DOWN.into()
            } else {
                error.to_string()
            }
        })?;
    loop {
        match accepted.recv_timeout(POLL) {
            Ok(()) if is_quit || !stopping.load(Ordering::Acquire) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) if !stopping.load(Ordering::Acquire) => {}
            _ => return Err(SHUTTING_DOWN.into()),
        }
    }
}

fn subscribe(pipe: &mut File, updates: &Mutex<Updates>, stopping: &AtomicBool) {
    let (send, receive) = mpsc::sync_channel(MAX_PENDING_UPDATES);
    let send = Arc::new(send);
    lock(updates).subscribe(Listener::Pipe(Arc::clone(&send)));
    let listener_id = Arc::downgrade(&send);
    drop(send);
    subscribe_until_disconnect(pipe, receive, stopping);
    lock(updates).listeners.retain(|listener| match listener {
        Listener::Pipe(sender) => !std::ptr::eq(Arc::as_ptr(sender), listener_id.as_ptr()),
        Listener::Local(_) => true,
    });
}

fn subscribe_until_disconnect(
    pipe: &mut File,
    receive: mpsc::Receiver<crate::daemon::Update>,
    stopping: &AtomicBool,
) {
    while !stopping.load(Ordering::Acquire) {
        match receive.recv_timeout(POLL) {
            Ok(update) => {
                if write_line(pipe, protocol::state(&update), stopping).is_err() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) if client_connected(pipe) => {}
            Err(_) => break,
        }
    }
}

fn client_connected(pipe: &File) -> bool {
    // SAFETY: the worker exclusively owns the connected pipe; no peek outputs are used.
    unsafe { PeekNamedPipe(HANDLE(pipe.as_raw_handle()), None, 0, None, None, None) }.is_ok()
}

fn write_line(pipe: &mut File, mut line: String, stopping: &AtomicBool) -> io::Result<()> {
    line.push('\n');
    let deadline = Instant::now() + WRITE_TIMEOUT;
    let mut bytes = line.as_bytes();
    while !bytes.is_empty() {
        let written = pipe.write(bytes)?;
        if written == 0 {
            if stopping.load(Ordering::Acquire) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(POLL);
        }
        bytes = &bytes[written..];
    }
    Ok(())
}
