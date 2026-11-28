//! Options, Hotkey to play a copied link: whether to use a hotkey, and which,
//! typed as words such as "ctrl+win+y" in a plain box, as StableSound does it
//! (log entry 14, Q3). A hotkey that cannot be read is refused with what is
//! wrong and how to write one, and focus goes back to the box.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::hotkey::{self, Hotkey};
use crate::message;
use crate::ui::{focus, get_text, set_text};

const EM_SETSEL: u32 = 0x00B1;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;

const IDD_HOTKEY: u16 = 113;
const IDC_K_USE: i32 = 1140;
const IDC_K_KEY: i32 = 1141;
const IDC_K_HOW: i32 = 1142;

/// What the window was opened with, and what the user chose.
pub struct Chosen {
    pub used: bool,
    pub key: Hotkey,
    /// What is in the box, as typed: shown again if the hotkey is refused.
    pub typed: String,
}

/// The user's choice, starting from `start`; None if they cancelled.
pub fn ask(owner: HWND, start: Chosen) -> Option<Chosen> {
    let mut chosen = start;
    let ok = unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        DialogBoxParamW(
            Some(instance.into()),
            PCWSTR(IDD_HOTKEY as usize as *const u16),
            Some(owner),
            Some(proc),
            LPARAM(&mut chosen as *mut Chosen as isize),
        ) == IDOK.0 as isize
    };
    ok.then_some(chosen)
}

/// Every letter in the box chosen, so typing replaces it.
fn choose_all(hwnd: HWND) {
    focus(hwnd, IDC_K_KEY);
    unsafe {
        let _ = SendDlgItemMessageW(hwnd, IDC_K_KEY, EM_SETSEL, WPARAM(0), LPARAM(-1));
    }
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    match message {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            let chosen = &*(lparam.0 as *const Chosen);
            let _ = SendDlgItemMessageW(
                hwnd,
                IDC_K_USE,
                BM_SETCHECK,
                WPARAM(chosen.used as usize),
                LPARAM(0),
            );
            set_text(hwnd, IDC_K_KEY, &chosen.typed);
            // Posted: set during WM_INITDIALOG, Windows moved it on to OK.
            if let Ok(first) = GetDlgItem(Some(hwnd), IDC_K_USE) {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_NEXTDLGCTL,
                    WPARAM(first.0 as usize),
                    LPARAM(1),
                );
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            if id == IDC_K_HOW {
                message::how_to(hwnd, hotkey::HOW_TO_WRITE);
                choose_all(hwnd);
                return 1;
            }
            if id == IDOK.0 {
                let chosen = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Chosen);
                let used =
                    SendDlgItemMessageW(hwnd, IDC_K_USE, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1;
                let typed = get_text(hwnd, IDC_K_KEY).trim().to_string();
                match Hotkey::parse_detailed(&typed) {
                    Ok(key) => chosen.key = key,
                    // Not used: whatever is in the box can wait, and the
                    // hotkey kept is the last good one.
                    Err(_) if !used => {}
                    Err(fault) => {
                        message::problem(
                            hwnd,
                            &format!("{}\n\n{}", fault.describe(&typed), hotkey::HOW_TO_WRITE),
                        );
                        choose_all(hwnd);
                        return 1;
                    }
                }
                chosen.used = used;
                chosen.typed = typed;
                let _ = EndDialog(hwnd, IDOK.0 as isize);
                return 1;
            }
            if id == IDCANCEL.0 {
                let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
                return 1;
            }
            0
        }
        _ => 0,
    }
}
