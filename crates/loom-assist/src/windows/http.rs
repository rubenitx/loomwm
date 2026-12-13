use std::{
    ffi::c_void,
    io::{self, BufReader, Cursor, Read},
    mem::size_of,
    ptr::{null, null_mut},
    sync::mpsc,
    thread,
    time::Instant,
};

use serde_json::Value;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{PCWSTR, w},
};
use zeroize::Zeroizing;

use super::{IDLE, Stop, receive};
use crate::{Provider, keys::Key};

struct Handle(*mut c_void);

impl Handle {
    fn checked(handle: *mut c_void) -> io::Result<Self> {
        if handle.is_null() {
            Err(transport_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub(super) struct Response {
    chunks: mpsc::Receiver<io::Result<Vec<u8>>>,
    pending: Cursor<Vec<u8>>,
    stop: Stop,
    closed: Stop,
}

impl Drop for Response {
    fn drop(&mut self) {
        self.closed.cancel();
    }
}

pub(super) fn post(
    provider: Provider,
    key: &Key,
    body: Value,
    stop: &Stop,
) -> io::Result<BufReader<Response>> {
    stop.check()?;
    let key = Key::parse(key.as_str())?;
    let closed = Stop::default();
    let cancelled = closed.clone();
    let (send, chunks) = mpsc::sync_channel(4);
    // WinHTTP is synchronous; keep the blocking OS call off the turn so Stop can
    // close the local MCP process immediately without racing an OS handle close.
    thread::Builder::new().spawn(move || {
        let result = download(provider, key, body, &cancelled, &send);
        if let Err(error) = result {
            let _ = send.send(Err(error));
        }
    })?;
    Ok(BufReader::new(Response {
        chunks,
        pending: Cursor::default(),
        stop: stop.clone(),
        closed,
    }))
}

fn download(
    provider: Provider,
    key: Key,
    body: Value,
    stop: &Stop,
    chunks: &mpsc::SyncSender<io::Result<Vec<u8>>>,
) -> io::Result<()> {
    stop.check()?;
    let (host, route, auth) = match provider {
        Provider::Claude => (
            w!("api.anthropic.com"),
            w!("/v1/messages"),
            "anthropic-version: 2023-06-01\r\nx-api-key: ",
        ),
        Provider::Codex => (
            w!("api.openai.com"),
            w!("/v1/responses"),
            "Authorization: Bearer ",
        ),
        Provider::Gemini => (
            w!("generativelanguage.googleapis.com"),
            w!("/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"),
            "x-goog-api-key: ",
        ),
    };
    let headers = Zeroizing::new(
        "Content-Type: application/json\r\nAccept: text/event-stream\r\n"
            .encode_utf16()
            .chain(auth.encode_utf16())
            .chain(key.as_str().encode_utf16())
            .chain("\r\n".encode_utf16())
            .collect::<Vec<_>>(),
    );
    drop(key);
    let body = serde_json::to_vec(&body)?;
    let length = u32::try_from(body.len())
        .map_err(|_| io::Error::other("Assistant request is too large"))?;
    // Fixed HTTPS origins, platform certificate validation and no redirects. Keys never enter URLs.
    let (_session, _connection, request) = unsafe {
        let session = Handle::checked(WinHttpOpen(
            w!("loomwm"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 45_000)
            .map_err(|_| transport_error())?;
        let connection = Handle::checked(WinHttpConnect(session.0, host, 443, 0))?;
        let request = Handle::checked(WinHttpOpenRequest(
            connection.0,
            w!("POST"),
            route,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .map_err(|_| transport_error())?;
        stop.check()?;
        WinHttpSendRequest(
            request.0,
            Some(&headers),
            Some(body.as_ptr().cast()),
            length,
            length,
            0,
        )
        .map_err(|_| transport_error())?;
        stop.check()?;
        WinHttpReceiveResponse(request.0, null_mut()).map_err(|_| transport_error())?;
        stop.check()?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            null_mut(),
        )
        .map_err(|_| transport_error())?;
        if status != 200 {
            // Never render raw HTTP errors: some providers echo invalid credentials.
            return Err(io::Error::other(format!(
                "Provider API returned HTTP {status}. Check the key, billing, and model access."
            )));
        }
        (session, connection, request)
    };
    drop(headers);
    let mut buffer = [0; 8192];
    loop {
        stop.check()?;
        let mut read = 0;
        unsafe {
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            )
            .map_err(|_| transport_error())?;
        }
        if read == 0 || chunks.send(Ok(buffer[..read as usize].to_vec())).is_err() {
            return Ok(());
        }
    }
}

fn transport_error() -> io::Error {
    io::Error::other("Provider HTTPS request failed or timed out")
}

impl Read for Response {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stop.check()?;
        let read = self.pending.read(buf)?;
        if read != 0 || buf.is_empty() {
            return Ok(read);
        }
        let Some(chunk) = receive(
            &self.chunks,
            &self.stop,
            Instant::now() + IDLE,
            "Provider API stopped sending output (60 seconds).",
        )?
        else {
            return Ok(0);
        };
        self.pending = Cursor::new(chunk?);
        self.pending.read(buf)
    }
}
