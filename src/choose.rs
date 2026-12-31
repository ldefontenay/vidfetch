//! Choosing several items in a list box, as BlisStudio does it (milestone 13
//! test, section 1): Shift with the arrows, Ctrl+Space, Ctrl+Up and Ctrl+Down,
//! and Ctrl+A. The arrows alone choose one, as before. What acts on one item
//! acts on the one with the focus.
//!
//! The keys are taken in the list box itself, so each window with such a
//! list, whatever its message loop, needs only `watch`.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::ui::say;

/// How many are chosen is said once the keys have rested, after the screen
/// reader has had its say about the list.
const COUNT_TIMER: usize = 91;
const COUNT_MS: u32 = 700;
const LBN_SELCHANGE: usize = 1;

fn send(lb: HWND, message: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(lb, message, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

/// The item with the focus.
pub fn focused(lb: HWND) -> Option<usize> {
    if send(lb, LB_GETCOUNT, 0, 0) <= 0 {
        return None;
    }
    usize::try_from(send(lb, LB_GETCARETINDEX, 0, 0)).ok()
}

/// Every item chosen, in order; the one with the focus if none is.
pub fn rows(lb: HWND) -> Vec<usize> {
    let n = send(lb, LB_GETSELCOUNT, 0, 0).max(0) as usize;
    let mut items = vec![0i32; n];
    if n > 0 {
        send(lb, LB_GETSELITEMS, n, items.as_mut_ptr() as isize);
    }
    let mut rows: Vec<usize> = items
        .into_iter()
        .filter_map(|i| usize::try_from(i).ok())
        .collect();
    if rows.is_empty() {
        rows.extend(focused(lb));
    }
    rows
}

pub fn several(lb: HWND) -> bool {
    send(lb, LB_GETSELCOUNT, 0, 0) > 1
}

/// The item `i` alone chosen, with the focus.
pub fn only(lb: HWND, i: usize) {
    send(lb, LB_SETSEL, 0, -1);
    send(lb, LB_SETSEL, 1, i as isize);
    send(lb, LB_SETANCHORINDEX, i, 0);
    send(lb, LB_SETCARETINDEX, i, 0);
}

/// The item `i` chosen as well as the others.
pub fn too(lb: HWND, i: usize) {
    send(lb, LB_SETSEL, 1, i as isize);
}

/// The focus on the item `i`: chosen alone, unless several are, which stay.
pub fn go_to(lb: HWND, i: usize) {
    if several(lb) {
        focus_on(lb, i);
    } else {
        only(lb, i);
    }
}

/// The focus on the item `i`, whatever is chosen: nothing is sent if it is
/// there already, so nothing is read out again.
pub fn focus_on(lb: HWND, i: usize) {
    if focused(lb) != Some(i) {
        send(lb, LB_SETCARETINDEX, i, 0);
    }
}

/// The text of the item `i`.
pub fn text(lb: HWND, i: usize) -> String {
    let n = send(lb, LB_GETTEXTLEN, i, 0).max(0) as usize;
    let mut buf = vec![0u16; n + 1];
    send(lb, LB_GETTEXT, i, buf.as_mut_ptr() as isize);
    String::from_utf16_lossy(&buf[..n])
}

/// A right click chooses the item it is on, as in File Explorer, and leaves
/// several chosen as they are if it is one of them.
pub fn under(lb: HWND, x: i32, y: i32) {
    let mut p = POINT { x, y };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(lb, &mut p);
    }
    let at = ((p.y as isize & 0xFFFF) << 16) | (p.x as isize & 0xFFFF);
    let r = send(lb, LB_ITEMFROMPOINT, 0, at);
    if (r >> 16) & 0xFFFF != 0 || focused(lb).is_none() {
        return;
    }
    let i = (r & 0xFFFF) as usize;
    if send(lb, LB_GETSEL, i, 0) > 0 {
        focus_on(lb, i);
    } else {
        only(lb, i);
    }
    changed(lb);
}

/// Ctrl+A: every item chosen, and how many said.
pub fn all(lb: HWND) {
    send(lb, LB_SETSEL, 1, -1);
    changed(lb);
    count_soon(lb);
}

/// Ctrl+Space: the item with the focus chosen, or not, as well as the others.
pub fn toggle(lb: HWND) {
    let Some(i) = focused(lb) else { return };
    let on = send(lb, LB_GETSEL, i, 0) > 0;
    send(lb, LB_SETSEL, usize::from(!on), i as isize);
    send(lb, LB_SETANCHORINDEX, i, 0);
    send(lb, LB_SETCARETINDEX, i, 0);
    changed(lb);
    let what = if on { "Not selected" } else { "Selected" };
    say(parent(lb), &format!("{what}. {}", count_words(lb)));
}

/// Ctrl+Up or Ctrl+Down: on to the next item without changing what is
/// chosen, saying it and whether it is chosen.
fn step(lb: HWND, down: bool) {
    let Some(i) = focused(lb) else { return };
    let last = send(lb, LB_GETCOUNT, 0, 0) as usize - 1;
    let to = if down {
        (i + 1).min(last)
    } else {
        i.saturating_sub(1)
    };
    send(lb, LB_SETCARETINDEX, to, 0);
    changed(lb);
    let state = if send(lb, LB_GETSEL, to, 0) > 0 {
        "selected"
    } else {
        "not selected"
    };
    let text = text(lb, to);
    say(
        parent(lb),
        &format!("{}, {state}.", text.trim_end_matches('.')),
    );
}

fn count_words(lb: HWND) -> String {
    match send(lb, LB_GETSELCOUNT, 0, 0) {
        n if n <= 0 => "Nothing selected.".into(),
        1 => "1 item selected.".into(),
        n => format!("{n} items selected."),
    }
}

fn count_soon(lb: HWND) {
    unsafe {
        SetTimer(Some(lb), COUNT_TIMER, COUNT_MS, None);
    }
}

fn parent(lb: HWND) -> HWND {
    unsafe { GetParent(lb) }.unwrap_or_default()
}

/// Tells the window that what is chosen has changed, which the list box does
/// itself only for its own keys.
fn changed(lb: HWND) {
    let id = unsafe { GetDlgCtrlID(lb) } as usize;
    send(
        parent(lb),
        WM_COMMAND,
        (LBN_SELCHANGE << 16) | id,
        lb.0 as isize,
    );
}

/// Takes the keys in the list box `lb`; Ctrl+C there sends its window the
/// command `copy`, unless that is 0.
pub fn watch(lb: HWND, copy: i32) {
    unsafe {
        let _ = SetWindowSubclass(lb, Some(keys), 1, copy as usize);
    }
}

unsafe extern "system" fn keys(
    lb: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    copy: usize,
) -> LRESULT {
    let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
    let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
    let key = VIRTUAL_KEY(wparam.0 as u16);
    match message {
        WM_KEYDOWN if ctrl && !shift && !down(VK_MENU) => {
            match key {
                VK_SPACE => toggle(lb),
                VK_UP | VK_DOWN => step(lb, key == VK_DOWN),
                VK_A => all(lb),
                VK_C if copy != 0 => {
                    send(parent(lb), WM_COMMAND, copy, 0);
                }
                _ => return DefSubclassProc(lb, message, wparam, lparam),
            }
            return LRESULT(0);
        }
        // The characters those keys make as well.
        WM_CHAR if ctrl && matches!(wparam.0, 1 | 3 | 0x20) => return LRESULT(0),
        WM_KEYDOWN if shift && !ctrl => {
            let r = DefSubclassProc(lb, message, wparam, lparam);
            if [VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT].contains(&key) {
                count_soon(lb);
            }
            return r;
        }
        WM_TIMER if wparam.0 == COUNT_TIMER => {
            let _ = KillTimer(Some(lb), COUNT_TIMER);
            if several(lb) {
                say(parent(lb), &count_words(lb));
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(lb, message, wparam, lparam)
}
