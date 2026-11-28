//! HTTPS through WinHTTP, which is part of Windows: no TLS crate to ship.
//! Synchronous; call it from the worker thread, never the UI thread.
//!
//! A file download: yt-dlp, from its release on GitHub. From Video Scribe's
//! net.rs, as it came from Photo Scribe's.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const AGENT: &str = concat!(
    "VidFetch/",
    env!("CARGO_PKG_VERSION"),
    " (Windows app that downloads videos)"
);

/// Closes a WinHTTP handle when dropped.
struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn last_error(what: &str) -> String {
    let code = unsafe { windows::Win32::Foundation::GetLastError() }.0;
    let e = windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code));
    let plain = match code {
        12002 => "the server took too long to answer".to_string(),
        12007 => {
            "the server's name could not be found; is the internet connection working?".to_string()
        }
        12029 | 12030 => "the connection to the server failed or was dropped".to_string(),
        12175 => "the secure connection could not be set up".to_string(),
        _ => e.message().trim().to_string(),
    };
    format!("{what}: {plain} (WinHTTP error {code})")
}

/// A file from `https://{host}{path}`, following redirects, reporting (bytes
/// so far, total or 0) as it arrives. None if `stop` is set on the way.
pub fn download(
    host: &str,
    path: &str,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Option<Vec<u8>>, String> {
    request(host, path, None, AGENT, "", stop, progress)
}

/// JSON sent to `https://{host}{path}`, and the answer: YouTube's own
/// search and details (youtube.rs). None if `stop` is set on the way.
pub fn post_json(
    host: &str,
    path: &str,
    body: &str,
    stop: &AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    post_json_as(host, path, body, AGENT, "", stop)
}

/// `post_json` as another program, `agent`, with more `headers`, each
/// ending in "\r\n": YouTube's own apps, for a video's sound (youtube.rs).
pub fn post_json_as(
    host: &str,
    path: &str,
    body: &str,
    agent: &str,
    headers: &str,
    stop: &AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    request(
        host,
        path,
        Some(body.as_bytes()),
        agent,
        headers,
        stop,
        &mut |_, _| {},
    )
}

/// A GET, or a POST of JSON when there is a `body`.
fn request(
    host: &str,
    path: &str,
    body: Option<&[u8]>,
    agent: &str,
    headers: &str,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Option<Vec<u8>>, String> {
    unsafe {
        let session = Handle(WinHttpOpen(
            &HSTRING::from(agent),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(last_error("Could not start WinHTTP"));
        }
        let _ = WinHttpSetTimeouts(session.0, 30_000, 30_000, 60_000, 60_000);
        let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0));
        if connect.0.is_null() {
            return Err(last_error(&format!("Could not connect to {host}")));
        }
        let req = Handle(WinHttpOpenRequest(
            connect.0,
            &HSTRING::from(if body.is_some() { "POST" } else { "GET" }),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err(last_error("Could not create the request"));
        }
        let sent = match body {
            Some(b) => {
                let headers: Vec<u16> = format!("Content-Type: application/json\r\n{headers}")
                    .trim_end()
                    .encode_utf16()
                    .collect();
                WinHttpSendRequest(
                    req.0,
                    Some(&headers),
                    Some(b.as_ptr() as *const core::ffi::c_void),
                    b.len() as u32,
                    b.len() as u32,
                    0,
                )
            }
            None => WinHttpSendRequest(req.0, None, None, 0, 0, 0),
        };
        sent.map_err(|_| last_error(&format!("Could not send the request to {host}")))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|_| last_error(&format!("No answer from {host}")))?;
        let number = |query| {
            let mut n = 0u32;
            let mut size = 4u32;
            let _ = WinHttpQueryHeaders(
                req.0,
                query | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut n as *mut u32 as _),
                &mut size,
                std::ptr::null_mut(),
            );
            n
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE);
        if status != 200 {
            return Err(format!("{host} answered with status {status}"));
        }
        let total = number(WINHTTP_QUERY_CONTENT_LENGTH) as u64;
        let mut data = Vec::with_capacity(total as usize);
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let mut available = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut available)
                .map_err(|_| last_error(&format!("The download from {host} was cut off")))?;
            if available == 0 {
                break;
            }
            let start = data.len();
            data.resize(start + available as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(req.0, data[start..].as_mut_ptr() as _, available, &mut read)
                .map_err(|_| last_error(&format!("The download from {host} was cut off")))?;
            data.truncate(start + read as usize);
            progress(data.len() as u64, total);
        }
        Ok(Some(data))
    }
}

/// Why a piece could not be had.
#[derive(Debug, PartialEq)]
pub enum PieceError {
    /// The address has expired or was refused (401, 403, 404, 410): a fresh
    /// one is needed.
    Expired,
    /// Anything else: the network, or an answer that makes no sense.
    Failed(String),
}

/// A connection to one host kept open, for asking for one file piece by
/// piece, by position: the player's sound from YouTube (stream.rs). Kept
/// open, so each piece needs no new secure connection.
pub struct Pieces {
    _session: Handle,
    connect: Handle,
    host: String,
}

// WinHTTP's handles may be used from any thread, and each piece is a request
// of its own.
unsafe impl Send for Pieces {}
unsafe impl Sync for Pieces {}

impl Pieces {
    pub fn open(host: &str) -> Result<Pieces, String> {
        unsafe {
            let session = Handle(WinHttpOpen(
                &HSTRING::from(AGENT),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            if session.0.is_null() {
                return Err(last_error("Could not start WinHTTP"));
            }
            let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 15_000);
            let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0));
            if connect.0.is_null() {
                return Err(last_error(&format!("Could not connect to {host}")));
            }
            Ok(Pieces {
                _session: session,
                connect,
                host: host.to_string(),
            })
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// Bytes `from` to `to`, both included, of `path`, and the length of the
    /// whole file. Fewer than asked for if the connection dropped on the way.
    pub fn get(&self, path: &str, from: u64, to: u64) -> Result<(Vec<u8>, u64), PieceError> {
        let failed = |what: &str| PieceError::Failed(last_error(what));
        unsafe {
            let req = Handle(WinHttpOpenRequest(
                self.connect.0,
                &HSTRING::from("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if req.0.is_null() {
                return Err(failed("Could not create the request"));
            }
            let range: Vec<u16> = format!("Range: bytes={from}-{to}").encode_utf16().collect();
            WinHttpSendRequest(req.0, Some(&range), None, 0, 0, 0)
                .map_err(|_| failed(&format!("Could not ask {}", self.host)))?;
            WinHttpReceiveResponse(req.0, std::ptr::null_mut())
                .map_err(|_| failed(&format!("No answer from {}", self.host)))?;
            let mut status = 0u32;
            let mut size = 4u32;
            let _ = WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as _),
                &mut size,
                std::ptr::null_mut(),
            );
            let header = |query| {
                let mut buf = [0u16; 256];
                let mut size = (buf.len() * 2) as u32;
                WinHttpQueryHeaders(
                    req.0,
                    query,
                    PCWSTR::null(),
                    Some(buf.as_mut_ptr() as _),
                    &mut size,
                    std::ptr::null_mut(),
                )
                .ok()
                .map(|_| String::from_utf16_lossy(&buf[..size as usize / 2]))
            };
            let total = match status {
                206 => {
                    let range = header(WINHTTP_QUERY_CONTENT_RANGE).unwrap_or_default();
                    let (start, total) = content_range(&range).ok_or_else(|| {
                        PieceError::Failed(format!(
                            "{} gave a piece without saying where it is",
                            self.host
                        ))
                    })?;
                    if start != from {
                        return Err(PieceError::Failed(format!(
                            "{} gave the wrong piece",
                            self.host
                        )));
                    }
                    total
                }
                200 if from == 0 => header(WINHTTP_QUERY_CONTENT_LENGTH)
                    .and_then(|n| n.trim().parse().ok())
                    .unwrap_or(0),
                401 | 403 | 404 | 410 => return Err(PieceError::Expired),
                _ => {
                    return Err(PieceError::Failed(format!(
                        "{} answered with status {status}",
                        self.host
                    )))
                }
            };
            let wanted = (to - from + 1) as usize;
            let mut data = Vec::with_capacity(wanted);
            while data.len() < wanted {
                let mut available = 0u32;
                if WinHttpQueryDataAvailable(req.0, &mut available).is_err() || available == 0 {
                    break;
                }
                let start = data.len();
                let take = (available as usize).min(wanted - start);
                data.resize(start + take, 0);
                let mut read = 0u32;
                if WinHttpReadData(
                    req.0,
                    data[start..].as_mut_ptr() as _,
                    take as u32,
                    &mut read,
                )
                .is_err()
                {
                    data.truncate(start);
                    break;
                }
                data.truncate(start + read as usize);
                if read == 0 {
                    break;
                }
            }
            if data.is_empty() {
                return Err(failed(&format!("The sound from {} was cut off", self.host)));
            }
            Ok((data, total))
        }
    }
}

/// Where a piece starts, and the whole file's length, from a Content-Range
/// header: "bytes 0-999/123456".
fn content_range(header: &str) -> Option<(u64, u64)> {
    let rest = header.trim().strip_prefix("bytes ")?;
    let (span, total) = rest.split_once('/')?;
    let (start, _) = span.split_once('-')?;
    Some((start.trim().parse().ok()?, total.trim().parse().ok()?))
}

/// SHA-256 through CNG, which is part of Windows.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    unsafe {
        let _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out);
    }
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_where_a_piece_is() {
        assert_eq!(content_range("bytes 0-999/123456"), Some((0, 123456)));
        assert_eq!(
            content_range("bytes 2000000-2999999/3449447"),
            Some((2000000, 3449447))
        );
        assert_eq!(content_range("bytes */3449447"), None);
        assert_eq!(content_range(""), None);
    }

    #[test]
    fn sha256_matches_the_standard() {
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
