//! The sound of a YouTube video, read in pieces of 1 MB, each asked for by
//! its position, and handed to Media Foundation as if it were a file.
//!
//! Why: given the address itself, Media Foundation reads the whole sound as
//! one long stream, and YouTube holds such a stream back to barely twice the
//! speed it plays at, so a slow moment breaks the sound up; and jumping ahead
//! meant reading everything up to that point. A piece of 1 MB comes in under a
//! second (log entry 12), and jumping ahead asks only for the piece there.
//! The idea is foo_ytpyp's, from its library lib_YTPYP (MIT, Aman Kumar Gupta).
//!
//! The piece after the one being read is fetched meanwhile, and the pieces
//! read are kept a while, so playing again, or going back, asks for nothing.
//! When YouTube says the address has expired, after a long pause, a fresh one
//! is asked for, and reading carries on at the same place.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::core::{implement, Ref, Result as WinResult, HRESULT};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STREAM_SEEK,
    STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};

use crate::net::{PieceError, Pieces};

const PIECE: u64 = 1 << 20;
/// Pieces kept, besides the first, which holds what the file is: 32 MB at
/// most, about half an hour of sound.
const KEPT: usize = 32;
/// Streams kept open: the one playing, and the one before or after it.
const OPEN: usize = 3;

/// Whether `address` is read in pieces: YouTube's sound.
pub fn is_piecewise(address: &str) -> bool {
    split(address).is_some_and(|(host, _)| host.ends_with(".googlevideo.com"))
}

/// The kind of file at `address`, for Media Foundation: what YouTube's
/// address says it is.
pub fn mime_of(address: &str) -> String {
    let m = address
        .split(['?', '&'])
        .find_map(|p| p.strip_prefix("mime="))
        .unwrap_or("audio%2Fmp4");
    m.replace("%2F", "/").replace("%2f", "/")
}

fn split(address: &str) -> Option<(String, String)> {
    let rest = address.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    Some((rest[..slash].to_string(), rest[slash..].to_string()))
}

/// Which video each address is the sound of, so a fresh one can be asked for.
static VIDEOS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Notes that `address` is the sound of the video `id`.
pub fn belongs_to(address: &str, id: &str) {
    let mut all = VIDEOS.lock().unwrap();
    all.retain(|(a, _)| a != address);
    all.push((address.to_string(), id.to_string()));
    if all.len() > 50 {
        all.remove(0);
    }
}

fn video_of(address: &str) -> Option<String> {
    VIDEOS
        .lock()
        .unwrap()
        .iter()
        .find(|(a, _)| a == address)
        .map(|(_, id)| id.clone())
}

static STREAMS: Mutex<Vec<Arc<Remote>>> = Mutex::new(Vec::new());

/// The sound at `address` as a stream Media Foundation can read. Its first
/// piece is fetched now, so this blocks: call it from the player's thread.
pub fn open(address: &str) -> Result<IStream, String> {
    Ok(Reader::new(remote(address)?, 0).into())
}

/// The sound at `address` from the part that holds `secs`: its header, then
/// that part and all after it, as one file that begins there, so Media
/// Foundation need not step through every part before it. Where that part
/// starts, in seconds. None if YouTube's file has no index of its parts.
pub fn open_at(address: &str, secs: f64) -> Result<Option<(IStream, f64)>, String> {
    let r = remote(address)?;
    let Some(&(start, offset)) = r.parts.iter().rev().find(|(t, _)| *t <= secs) else {
        return Ok(None);
    };
    Ok(Some((Reader::new(r, offset).into(), start)))
}

fn remote(address: &str) -> Result<Arc<Remote>, String> {
    let remote = {
        let all = STREAMS.lock().unwrap();
        all.iter().find(|r| r.address == address).cloned()
    };
    let remote = match remote {
        Some(r) => r,
        None => {
            let r = Remote::open(address)?;
            let mut all = STREAMS.lock().unwrap();
            all.push(r.clone());
            if all.len() > OPEN {
                all.remove(0);
            }
            r
        }
    };
    Ok(remote)
}

struct Where {
    host: String,
    path: String,
    net: Arc<Pieces>,
    /// When a fresh address was last asked for.
    refreshed: Option<Instant>,
}

#[derive(Default)]
struct Kept {
    have: HashMap<u64, Arc<Vec<u8>>>,
    fetching: HashSet<u64>,
    /// The piece read last: those furthest from it are let go first.
    last: u64,
}

struct Remote {
    /// The address it was opened with, which names it.
    address: String,
    total: u64,
    /// The header, before the index: what the file is, and its sound's kind.
    head: u64,
    /// Where each part starts: in seconds, and in the file.
    parts: Vec<(f64, u64)>,
    at: Mutex<Where>,
    kept: Mutex<Kept>,
    came: Condvar,
}

impl Remote {
    fn open(address: &str) -> Result<Arc<Remote>, String> {
        let (host, path) = split(address).ok_or("it is not a web address VidFetch can read")?;
        let net = Arc::new(Pieces::open(&host)?);
        let mut at = Where {
            host,
            path,
            net,
            refreshed: None,
        };
        let (first, total) = fetch(address, &mut at, 0, PIECE - 1)?;
        if total == 0 {
            return Err("YouTube did not say how long the sound is".into());
        }
        let (head, parts) = index(&first).unwrap_or((0, Vec::new()));
        let mut kept = Kept::default();
        kept.have.insert(0, Arc::new(first));
        Ok(Arc::new(Remote {
            address: address.to_string(),
            total,
            head,
            parts,
            at: Mutex::new(at),
            kept: Mutex::new(kept),
            came: Condvar::new(),
        }))
    }

    fn pieces(&self) -> u64 {
        self.total.div_ceil(PIECE)
    }

    /// Piece `n`, fetched if need be; the next one is fetched meanwhile.
    fn piece(self: &Arc<Self>, n: u64) -> Result<Arc<Vec<u8>>, String> {
        let got = self.wait_for(n)?;
        self.kept.lock().unwrap().last = n;
        if n + 1 < self.pieces() {
            let next = self.clone();
            let ahead = {
                let mut k = self.kept.lock().unwrap();
                let wanted = !k.have.contains_key(&(n + 1)) && !k.fetching.contains(&(n + 1));
                if wanted {
                    k.fetching.insert(n + 1);
                }
                wanted
            };
            if ahead {
                std::thread::spawn(move || next.fill(n + 1));
            }
        }
        Ok(got)
    }

    fn wait_for(self: &Arc<Self>, n: u64) -> Result<Arc<Vec<u8>>, String> {
        let mut k = self.kept.lock().unwrap();
        let started = Instant::now();
        loop {
            if let Some(p) = k.have.get(&n) {
                return Ok(p.clone());
            }
            if !k.fetching.contains(&n) {
                break;
            }
            if started.elapsed() > Duration::from_secs(60) {
                return Err("the sound stopped coming from YouTube".into());
            }
            k = self
                .came
                .wait_timeout(k, Duration::from_millis(500))
                .unwrap()
                .0;
        }
        k.fetching.insert(n);
        drop(k);
        self.fill(n);
        self.kept
            .lock()
            .unwrap()
            .have
            .get(&n)
            .cloned()
            .ok_or_else(|| "the sound stopped coming from YouTube".to_string())
    }

    /// Fetches piece `n`, already marked as being fetched, and keeps it.
    fn fill(&self, n: u64) {
        let from = n * PIECE;
        let to = (from + PIECE).min(self.total) - 1;
        let got = {
            let mut at = self.at.lock().unwrap();
            fetch(&self.address, &mut at, from, to)
        };
        let mut k = self.kept.lock().unwrap();
        k.fetching.remove(&n);
        if let Ok((data, _)) = got {
            k.have.insert(n, Arc::new(data));
            while k.have.len() > KEPT + 1 {
                let last = k.last;
                let far = k
                    .have
                    .keys()
                    .copied()
                    .filter(|&p| p != 0)
                    .max_by_key(|&p| p.abs_diff(last));
                match far {
                    Some(p) => k.have.remove(&p),
                    None => break,
                };
            }
        }
        self.came.notify_all();
    }

    /// Copies what is at `at` into `out`; how much. Short only at the end.
    fn read(self: &Arc<Self>, at: u64, out: &mut [u8]) -> Result<usize, String> {
        let mut done = 0;
        while done < out.len() && at + (done as u64) < self.total {
            let pos = at + done as u64;
            let piece = self.piece(pos / PIECE)?;
            let inside = (pos % PIECE) as usize;
            if inside >= piece.len() {
                return Err("YouTube sent less of the sound than it said".into());
            }
            let n = (piece.len() - inside).min(out.len() - done);
            out[done..done + n].copy_from_slice(&piece[inside..inside + n]);
            done += n;
        }
        Ok(done)
    }
}

/// The header's length, and where each part starts, in seconds and in the
/// file, from the index (`sidx`) YouTube puts after the header of an MP4 in
/// parts. None if there is none.
fn index(first: &[u8]) -> Option<(u64, Vec<(f64, u64)>)> {
    let be32 = |at: usize| -> Option<u64> {
        Some(u32::from_be_bytes(first.get(at..at + 4)?.try_into().ok()?) as u64)
    };
    let be64 = |at: usize| -> Option<u64> {
        Some(u64::from_be_bytes(first.get(at..at + 8)?.try_into().ok()?))
    };
    let mut at = 0usize;
    loop {
        let size = be32(at)? as usize;
        let kind = first.get(at + 4..at + 8)?;
        if kind == b"moof" || size < 8 {
            return None;
        }
        if kind == b"sidx" {
            break;
        }
        at += size;
    }
    let sidx = at;
    let size = be32(sidx)?;
    let version = *first.get(sidx + 8)?;
    let scale = be32(sidx + 16)? as f64;
    let (mut time, mut offset, mut o) = if version == 0 {
        (be32(sidx + 20)?, be32(sidx + 24)?, sidx + 28)
    } else {
        (be64(sidx + 20)?, be64(sidx + 28)?, sidx + 36)
    };
    if scale <= 0.0 {
        return None;
    }
    let count = be32(o)? & 0xFFFF;
    o += 4;
    offset += sidx as u64 + size;
    let mut parts = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let bytes = be32(o)? & 0x7FFF_FFFF;
        let length = be32(o + 4)?;
        parts.push((time as f64 / scale, offset));
        offset += bytes;
        time += length;
        o += 12;
    }
    Some((sidx as u64, parts))
}

/// Bytes `from` to `to` of the sound, whole: a piece cut short is finished,
/// a dropped connection tried again, and an expired address replaced.
fn fetch(address: &str, at: &mut Where, from: u64, to: u64) -> Result<(Vec<u8>, u64), String> {
    let mut data = Vec::with_capacity((to - from + 1) as usize);
    let mut total = 0;
    let mut tries = 0;
    let mut to = to;
    while (data.len() as u64) < to - from + 1 {
        let start = from + data.len() as u64;
        match at.net.get(&at.path, start, to) {
            Ok((piece, size)) => {
                if size > 0 {
                    total = size;
                    // A file smaller than the piece asked for ends sooner.
                    to = to.min(size - 1);
                }
                data.extend_from_slice(&piece);
                tries = 0;
                if size > 0 && size <= from {
                    break;
                }
            }
            Err(PieceError::Expired) => {
                refresh(address, at)?;
            }
            Err(PieceError::Failed(why)) => {
                tries += 1;
                if tries > 3 {
                    return Err(why);
                }
                std::thread::sleep(Duration::from_millis(500 * tries));
            }
        }
    }
    Ok((data, total))
}

/// A fresh address for the same sound, from YouTube, when the old one has
/// expired or been refused.
fn refresh(address: &str, at: &mut Where) -> std::result::Result<(), String> {
    let expired = "YouTube no longer accepts this sound's address".to_string();
    if at
        .refreshed
        .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
    {
        return Err(expired);
    }
    at.refreshed = Some(Instant::now());
    let id = video_of(address).ok_or(expired.clone())?;
    let fresh = crate::youtube::sound(&id, &AtomicBool::new(false))?;
    let (host, path) = split(&fresh).ok_or(expired)?;
    if host != at.net.host() {
        at.net = Arc::new(Pieces::open(&host)?);
    }
    at.host = host;
    at.path = path;
    Ok(())
}

/// What Media Foundation reads: a place in one sound.
#[implement(IStream)]
struct Reader {
    remote: Arc<Remote>,
    /// Where in the file it carries on after the header; nought for the
    /// whole file as it is.
    from: u64,
    at: Mutex<u64>,
}

impl Reader {
    fn new(remote: Arc<Remote>, from: u64) -> Reader {
        let from = if from <= remote.head { 0 } else { from };
        Reader {
            remote,
            from,
            at: Mutex::new(0),
        }
    }

    fn size(&self) -> u64 {
        match self.from {
            0 => self.remote.total,
            from => self.remote.head + self.remote.total - from,
        }
    }

    /// Reads at `at` in what it shows: the header, then the file from `from`.
    fn read(&self, at: u64, out: &mut [u8]) -> Result<usize, String> {
        if self.from == 0 {
            return self.remote.read(at, out);
        }
        let head = self.remote.head;
        let mut done = 0;
        if at < head {
            let n = ((head - at) as usize).min(out.len());
            done = self.remote.read(at, &mut out[..n])?;
            if done < n {
                return Ok(done);
            }
        }
        if done < out.len() {
            let place = self.from + (at + done as u64 - head);
            done += self.remote.read(place, &mut out[done..])?;
        }
        Ok(done)
    }
}

impl ISequentialStream_Impl for Reader_Impl {
    fn Read(&self, pv: *mut core::ffi::c_void, cb: u32, pcbread: *mut u32) -> HRESULT {
        if pv.is_null() {
            return E_INVALIDARG;
        }
        let out = unsafe { std::slice::from_raw_parts_mut(pv as *mut u8, cb as usize) };
        let mut at = self.at.lock().unwrap();
        match self.read(*at, out) {
            Ok(n) => {
                *at += n as u64;
                if !pcbread.is_null() {
                    unsafe { *pcbread = n as u32 };
                }
                if n < cb as usize {
                    S_FALSE
                } else {
                    S_OK
                }
            }
            Err(_) => E_FAIL,
        }
    }

    fn Write(&self, _: *const core::ffi::c_void, _: u32, _: *mut u32) -> HRESULT {
        E_NOTIMPL
    }
}

impl IStream_Impl for Reader_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, to: *mut u64) -> WinResult<()> {
        let mut at = self.at.lock().unwrap();
        let base = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *at as i64,
            STREAM_SEEK_END => self.size() as i64,
            _ => return Err(E_INVALIDARG.into()),
        };
        let place = base + by;
        if place < 0 {
            return Err(E_INVALIDARG.into());
        }
        *at = place as u64;
        if !to.is_null() {
            unsafe { *to = *at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> WinResult<()> {
        Ok(())
    }

    fn Revert(&self) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, stat: *mut STATSTG, _: &STATFLAG) -> WinResult<()> {
        if stat.is_null() {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            *stat = STATSTG {
                r#type: 2, // STGTY_STREAM
                cbSize: self.size(),
                ..Default::default()
            };
        }
        Ok(())
    }

    fn Clone(&self) -> WinResult<IStream> {
        Ok(Reader {
            remote: self.remote.clone(),
            from: self.from,
            at: Mutex::new(*self.at.lock().unwrap()),
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box: its size, its kind, and what is in it.
    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }

    #[test]
    fn reads_where_each_part_starts() {
        let mut sidx = vec![0, 0, 0, 0]; // version 0, no flags
        sidx.extend(1u32.to_be_bytes()); // reference id
        sidx.extend(44100u32.to_be_bytes()); // time scale
        sidx.extend(0u32.to_be_bytes()); // earliest time
        sidx.extend(0u32.to_be_bytes()); // first part right after
        sidx.extend([0, 0, 0, 3]); // three parts
        for (bytes, length) in [(1000u32, 441000u32), (2000, 441000), (3000, 220500)] {
            sidx.extend(bytes.to_be_bytes());
            sidx.extend(length.to_be_bytes());
            sidx.extend(0x9000_0000u32.to_be_bytes());
        }
        let mut file = mp4_box(b"ftyp", &[0; 16]);
        file.extend(mp4_box(b"moov", &[0; 100]));
        let head = file.len() as u64;
        let index_box = mp4_box(b"sidx", &sidx);
        let after = head + index_box.len() as u64;
        file.extend(index_box);
        file.extend(mp4_box(b"moof", &[0; 8]));
        let (h, parts) = index(&file).unwrap();
        assert_eq!(h, head);
        assert_eq!(
            parts,
            vec![(0.0, after), (10.0, after + 1000), (20.0, after + 3000)]
        );
        // No index: Media Foundation finds the place itself.
        let mut plain = mp4_box(b"ftyp", &[0; 16]);
        plain.extend(mp4_box(b"moov", &[0; 100]));
        plain.extend(mp4_box(b"moof", &[0; 8]));
        assert_eq!(index(&plain), None);
        assert_eq!(index(&[]), None);
    }

    /// An address YouTube no longer accepts, as after a long pause: a fresh
    /// one is asked for, and reading carries on at the same place.
    /// `cargo test expired -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn carries_on_when_the_address_expires() {
        let id = "dQw4w9WgXcQ";
        let url = crate::youtube::sound(id, &AtomicBool::new(false)).unwrap();
        belongs_to(&url, id);
        let r = remote(&url).unwrap();
        assert!(url.contains("sig="), "nothing to spoil");
        // Spoil its signature, as YouTube refuses an expired one.
        {
            let mut at = r.at.lock().unwrap();
            at.path = at.path.replace("sig=", "sig=XX");
        }
        let mut out = vec![0u8; 4096];
        let n = r.read(2 * PIECE + 10, &mut out).unwrap();
        assert_eq!(n, out.len());
        assert!(!r.at.lock().unwrap().path.contains("sig=XX"));
        println!("carried on with a fresh address");
    }

    #[test]
    fn knows_youtubes_sound() {
        let a = "https://rr3---sn-aigl6nze.googlevideo.com/videoplayback?expire=1&itag=140&mime=audio%2Fmp4&dur=212";
        assert!(is_piecewise(a));
        assert_eq!(mime_of(a), "audio/mp4");
        assert_eq!(
            mime_of("https://x.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4"),
            "video/mp4"
        );
        assert!(!is_piecewise("https://www.youtube.com/watch?v=abc"));
        assert!(!is_piecewise(r"C:\Videos\a.m4a"));
        assert!(!is_piecewise("http://x.googlevideo.com/videoplayback"));
    }
}
