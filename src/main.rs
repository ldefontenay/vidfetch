#![windows_subsystem = "windows"]

//! VidFetch: downloads videos and playlists from YouTube and other sites,
//! with a screen reader first. Built from Video Scribe's parts; see PLAN.md.

mod addvideo;
mod announce;
mod captions;
mod channels;
mod chapters;
mod config;
mod downloads;
mod history;
mod hotkey;
mod hotkeybox;
mod import;
mod job;
mod library;
mod listen;
mod media;
mod message;
mod namebox;
mod net;
mod newer;
mod places;
mod player;
mod queue;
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
