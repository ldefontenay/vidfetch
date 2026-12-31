#![windows_subsystem = "windows"]

//! VidFetch: downloads videos and playlists from YouTube and other sites,
//! with a screen reader first. Built from Video Scribe's parts; see PLAN.md.

mod addvideo;
mod announce;
mod captions;
mod channels;
mod chapters;
mod choose;
mod config;
mod downloads;
mod history;
mod hotkey;
mod import;
mod job;
mod library;
mod listen;
mod media;
mod mediakeys;
mod message;
mod namebox;
mod net;
mod newer;
mod options;
mod places;
mod player;
mod queue;
mod report;
mod searchbox;
mod stream;
mod stretch;
mod tags;
mod ui;
mod youtube;
mod ytdlp;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetLastActivePopup, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

fn main() {
    let updated = std::env::args().any(|a| a == newer::UPDATED);
    let Some(_one) = one_copy(updated) else {
        return;
    };
    if updated {
        newer::tidy_after_update();
    }
    // The UI thread is a single-threaded apartment: the folder picker is a
    // COM object that insists on it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let first_run = !config::Config::exists();
    ui::run(config::Config::load(), first_run, updated);
}

/// Only one VidFetch runs at a time: two would both play a link copied
/// elsewhere, and only one could have the hotkey. Started again, VidFetch
/// brings the one running to the front and closes. Started by an update, it
/// waits for the old one to close. Held for as long as VidFetch runs.
fn one_copy(updated: bool) -> Option<HANDLE> {
    for _ in 0..if updated { 60 } else { 1 } {
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\VidFetch.OneCopy")).ok()?;
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(h);
            }
            let _ = CloseHandle(h);
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if updated {
        // The old one would not close: run anyway, rather than not at all.
        return Some(HANDLE::default());
    }
    unsafe {
        if let Ok(main) = FindWindowW(w!("#32770"), w!("VidFetch")) {
            if IsIconic(main).as_bool() {
                let _ = ShowWindow(main, SW_RESTORE);
            }
            let _ = SetForegroundWindow(GetLastActivePopup(main));
        }
    }
    None
}

/// A string as a null-terminated UTF-16 buffer for Win32.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Keeps MAINTAINING-YOUTUBE.md, the monthly check-up, in step with the tests.
#[cfg(test)]
mod upkeep {
    use std::path::Path;

    /// The names of the live tests, those marked `#[ignore]`, under `dir`.
    fn live_tests(dir: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                live_tests(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let mut live = false;
                for line in text.lines().map(str::trim) {
                    if line.starts_with("#[ignore") {
                        live = true;
                    } else if let Some(rest) = line.strip_prefix("fn ").filter(|_| live) {
                        found.push(rest.split('(').next().unwrap().to_string());
                        live = false;
                    }
                }
            }
        }
    }

    #[test]
    fn the_check_up_names_every_live_test() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let guide = std::fs::read_to_string(root.join("MAINTAINING-YOUTUBE.md")).unwrap();
        let mut live = Vec::new();
        live_tests(&root.join("src"), &mut live);
        assert!(!live.is_empty());
        for name in &live {
            assert!(
                guide.contains(&format!("`{name}`")),
                "MAINTAINING-YOUTUBE.md does not name the live test {name}: \
                 see its section \"Keeping this check-up complete\""
            );
        }
        // Cargo says nothing is wrong when a name matches no test.
        for line in guide.lines().filter(|l| l.contains("-- --ignored")) {
            let after = line.split("cargo test ").nth(1).unwrap_or_default();
            let name = after.split(' ').next().unwrap_or_default();
            assert!(
                live.iter().any(|l| l == name),
                "MAINTAINING-YOUTUBE.md runs {name}, which is not a live test"
            );
        }
    }
}
