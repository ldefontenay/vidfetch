//! Options, All options (Ctrl+comma): every setting in one window, as
//! BlisStudio has it (milestone 13 test, section 4). The Options menu keeps
//! the few that are changed often. The hotkey is typed as words such as
//! "ctrl+win+y" in a plain box, as StableSound does it (log entry 14, Q3);
//! one that cannot be read is refused with what is wrong and how to write
//! one, and focus goes back to its box.

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{Config, FORMATS, QUALITIES};
use crate::hotkey::{self, Hotkey};
use crate::ui::{focus, get_text, pick_folder, set_text, speed_item, SPEEDS};
use crate::{message, wide};

const EM_SETSEL: u32 = 0x00B1;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;

const IDD_OPTIONS: u16 = 116;
const IDC_O_FOLDER: i32 = 1150;
const IDC_O_BROWSE: i32 = 1151;
const IDC_O_FORMAT: i32 = 1152;
const IDC_O_QUALITY: i32 = 1153;
const IDC_O_NUMBER: i32 = 1154;
const IDC_O_CAPTIONS: i32 = 1155;
const IDC_O_SPEED: i32 = 1156;
const IDC_O_NEXT: i32 = 1157;
const IDC_O_SILENCE: i32 = 1158;
const IDC_O_LOWER: i32 = 1159;
const IDC_O_LEVEL: i32 = 1160;
const IDC_O_OFFER: i32 = 1161;
const IDC_O_PLAY: i32 = 1162;
const IDC_O_USE_KEY: i32 = 1163;
const IDC_O_KEY: i32 = 1164;
const IDC_O_HOW: i32 = 1165;
const IDC_O_HOME: i32 = 1166;
const IDC_O_INSTALLED: i32 = 1167;

/// Which box the window opens on.
#[derive(Clone, Copy, PartialEq)]
pub enum Start {
    Folder,
    /// The hotkey was refused once the window had closed.
    Hotkey,
}

struct State {
    cfg: Config,
    start: Start,
}

/// The volumes offered for sound that is lowered: 5 to 100 percent, in the
/// steps F11 and F12 take.
fn levels() -> impl Iterator<Item = u32> {
    (1..=20).map(|i| i * 5)
}

fn nearest(all: impl Iterator<Item = f64>, to: f64) -> usize {
    all.enumerate()
        .min_by(|a, b| (a.1 - to).abs().total_cmp(&(b.1 - to).abs()))
        .map_or(0, |(i, _)| i)
}

fn level_at(percent: u32) -> usize {
    nearest(levels().map(f64::from), f64::from(percent))
}

fn speed_at(speed: f64) -> usize {
    nearest(SPEEDS.iter().copied(), speed)
}

/// The window, starting from `now`: the settings chosen, or None if the
/// user cancelled.
pub fn ask(owner: HWND, now: &Config, start: Start) -> Option<Config> {
    let mut state = State {
        cfg: now.clone(),
        start,
    };
    let ok = unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        DialogBoxParamW(
            Some(instance.into()),
            PCWSTR(IDD_OPTIONS as usize as *const u16),
            Some(owner),
            Some(proc),
            LPARAM(&mut state as *mut State as isize),
        ) == IDOK.0 as isize
    };
    ok.then_some(state.cfg)
}

fn check(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        let _ = SendDlgItemMessageW(hwnd, id, BM_SETCHECK, WPARAM(on as usize), LPARAM(0));
    }
}

fn checked(hwnd: HWND, id: i32) -> bool {
    unsafe { SendDlgItemMessageW(hwnd, id, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 }
}

fn fill<S: AsRef<str>>(hwnd: HWND, id: i32, items: impl Iterator<Item = S>, at: usize) {
    unsafe {
        for item in items {
            let t = wide(item.as_ref());
            let text = LPARAM(t.as_ptr() as isize);
            let _ = SendDlgItemMessageW(hwnd, id, CB_ADDSTRING, WPARAM(0), text);
        }
        let _ = SendDlgItemMessageW(hwnd, id, CB_SETCURSEL, WPARAM(at), LPARAM(0));
    }
}

fn chosen(hwnd: HWND, id: i32) -> usize {
    unsafe {
        SendDlgItemMessageW(hwnd, id, CB_GETCURSEL, WPARAM(0), LPARAM(0))
            .0
            .max(0) as usize
    }
}

/// The folder typed, or what is wrong with it. Quotes, as File Explorer's
/// Copy as path gives, are taken off.
fn folder(typed: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(typed.trim().trim_matches('"').trim());
    if path.as_os_str().is_empty() {
        return Err(
            "The folder for downloads is empty. Type a folder, such as C:\\Music\\VidFetch, or \
             choose one with Browse."
                .into(),
        );
    }
    if !path.is_absolute() {
        return Err(format!(
            "{} is not a whole folder name. Start with the drive, such as C:\\Music\\VidFetch, or \
             choose a folder with Browse.",
            path.display()
        ));
    }
    Ok(path)
}

/// What the window says now; or what is wrong, and the box it is in.
fn read(hwnd: HWND, cfg: &Config) -> Result<Config, (i32, String)> {
    let to = folder(&get_text(hwnd, IDC_O_FOLDER)).map_err(|why| (IDC_O_FOLDER, why))?;
    let same_folder = to == cfg.output_folder();
    if !same_folder {
        std::fs::create_dir_all(&to).map_err(|e| {
            (
                IDC_O_FOLDER,
                format!(
                    "Windows could not use the folder {}: {e}. Choose another, then press Save.",
                    to.display()
                ),
            )
        })?;
    }
    let use_key = checked(hwnd, IDC_O_USE_KEY);
    let typed = get_text(hwnd, IDC_O_KEY).trim().to_string();
    let play_hotkey = match Hotkey::parse_detailed(&typed) {
        Ok(key) => key,
        // Not used: the hotkey kept is the last good one.
        Err(_) if !use_key => cfg.play_hotkey,
        Err(fault) => {
            return Err((
                IDC_O_KEY,
                format!("{}\n\n{}", fault.describe(&typed), hotkey::HOW_TO_WRITE),
            ))
        }
    };
    Ok(Config {
        // The usual folder stays unwritten, so the settings can move with
        // the user's.
        output_folder: if same_folder {
            cfg.output_folder.clone()
        } else {
            Some(to)
        },
        format: FORMATS
            .get(chosen(hwnd, IDC_O_FORMAT))
            .map_or(cfg.format, |f| f.0),
        lines: QUALITIES
            .get(chosen(hwnd, IDC_O_QUALITY))
            .map_or(cfg.lines, |q| q.0),
        number: checked(hwnd, IDC_O_NUMBER),
        captions: checked(hwnd, IDC_O_CAPTIONS),
        // A speed or volume between two of those listed stays, unless
        // another is chosen.
        speed: match chosen(hwnd, IDC_O_SPEED) {
            at if at == speed_at(cfg.speed) => cfg.speed,
            at => SPEEDS.get(at).copied().unwrap_or(cfg.speed),
        },
        play_next: checked(hwnd, IDC_O_NEXT),
        cut_silence: checked(hwnd, IDC_O_SILENCE),
        lower: checked(hwnd, IDC_O_LOWER),
        lower_to: match chosen(hwnd, IDC_O_LEVEL) {
            at if at == level_at(cfg.lower_to) => cfg.lower_to,
            at => levels().nth(at).unwrap_or(cfg.lower_to),
        },
        offer_copied: checked(hwnd, IDC_O_OFFER),
        play_copied: checked(hwnd, IDC_O_PLAY),
        use_play_hotkey: use_key,
        play_hotkey,
        start_home: checked(hwnd, IDC_O_HOME),
        installed_ytdlp: checked(hwnd, IDC_O_INSTALLED),
        ..cfg.clone()
    })
}

/// Focus on a box, all of what is in it chosen, so typing replaces it.
fn correct(hwnd: HWND, id: i32) {
    focus(hwnd, id);
    unsafe {
        let _ = SendDlgItemMessageW(hwnd, id, EM_SETSEL, WPARAM(0), LPARAM(-1));
    }
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    match message {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            let s = &*(lparam.0 as *const State);
            let cfg = &s.cfg;
            set_text(
                hwnd,
                IDC_O_FOLDER,
                &cfg.output_folder().display().to_string(),
            );
            let at = FORMATS.iter().position(|f| f.0 == cfg.format).unwrap_or(0);
            fill(hwnd, IDC_O_FORMAT, FORMATS.iter().map(|f| f.1), at);
            let at = QUALITIES.iter().position(|q| q.0 == cfg.lines).unwrap_or(0);
            fill(hwnd, IDC_O_QUALITY, QUALITIES.iter().map(|q| q.1), at);
            check(hwnd, IDC_O_NUMBER, cfg.number);
            check(hwnd, IDC_O_CAPTIONS, cfg.captions);
            let speeds = SPEEDS.iter().map(|&x| speed_item(x));
            fill(hwnd, IDC_O_SPEED, speeds, speed_at(cfg.speed));
            check(hwnd, IDC_O_NEXT, cfg.play_next);
            check(hwnd, IDC_O_SILENCE, cfg.cut_silence);
            check(hwnd, IDC_O_LOWER, cfg.lower);
            let percents = levels().map(|l| format!("{l} percent"));
            fill(hwnd, IDC_O_LEVEL, percents, level_at(cfg.lower_to));
            check(hwnd, IDC_O_OFFER, cfg.offer_copied);
            check(hwnd, IDC_O_PLAY, cfg.play_copied);
            check(hwnd, IDC_O_USE_KEY, cfg.use_play_hotkey);
            set_text(hwnd, IDC_O_KEY, &cfg.play_hotkey.to_string());
            check(hwnd, IDC_O_HOME, cfg.start_home);
            check(hwnd, IDC_O_INSTALLED, cfg.installed_ytdlp);
            if s.start == Start::Hotkey {
                correct(hwnd, IDC_O_KEY);
            } else {
                focus(hwnd, IDC_O_FOLDER);
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                IDC_O_BROWSE => {
                    let from = PathBuf::from(get_text(hwnd, IDC_O_FOLDER));
                    if let Some(path) =
                        pick_folder(hwnd, Some(&from), "Choose the folder for downloads")
                    {
                        set_text(hwnd, IDC_O_FOLDER, &path.display().to_string());
                        // Heard, as focus lands on the folder chosen.
                        focus(hwnd, IDC_O_FOLDER);
                    }
                }
                IDC_O_HOW => {
                    message::how_to(hwnd, hotkey::HOW_TO_WRITE);
                    correct(hwnd, IDC_O_KEY);
                }
                x if x == IDOK.0 => {
                    let s = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State);
                    match read(hwnd, &s.cfg) {
                        Ok(new) => {
                            s.cfg = new;
                            let _ = EndDialog(hwnd, IDOK.0 as isize);
                        }
                        Err((at, why)) => {
                            message::problem(hwnd, &why);
                            correct(hwnd, at);
                        }
                    }
                }
                x if x == IDCANCEL.0 => {
                    let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
                }
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_of_each_list_is_offered() {
        assert_eq!(levels().nth(level_at(30)), Some(30));
        assert_eq!(levels().nth(level_at(0)), Some(5));
        assert_eq!(levels().nth(level_at(33)), Some(35));
        assert_eq!(SPEEDS[speed_at(1.0)], 1.0);
        assert_eq!(SPEEDS[speed_at(1.3)], 1.25);
    }

    #[test]
    fn a_folder_is_whole_or_refused() {
        assert_eq!(
            folder(" \"C:\\Music\\My sounds\" "),
            Ok(PathBuf::from("C:\\Music\\My sounds"))
        );
        assert!(folder("").is_err());
        assert!(folder("Music").is_err());
    }
}
