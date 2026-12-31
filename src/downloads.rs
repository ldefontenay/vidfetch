//! The list of downloads in the main window, and what is done to one from
//! the list itself: opening it, renaming it, moving it to the Recycle Bin,
//! and its context menu. Video Scribe's videos.rs, after NoteFetch's list.

use std::path::Path;
use std::time::SystemTime;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, POINT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, SHFileOperationW, SHOpenFolderAndSelectItems, ShellExecuteW,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::library::{self, Entry};
use crate::message;
use crate::wide;

/// When, in words with the month in letters and no colon, as NoteFetch's
/// names have it: "1 Nov 2026, 2130".
pub fn when(t: SystemTime) -> String {
    let Ok(since) = t.duration_since(SystemTime::UNIX_EPOCH) else {
        return String::new();
    };
    // 100-nanosecond steps since 1601.
    let ticks = since.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return String::new();
        }
    }
    const MO: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {} {}, {:02}{:02}",
        local.wDay,
        MO[(local.wMonth.clamp(1, 12) - 1) as usize],
        local.wYear,
        local.wHour,
        local.wMinute
    )
}

/// The line in the list; with `category`, the category it is in too,
/// unless that is Uncategorised.
pub fn item_text(e: &Entry, category: bool) -> String {
    if e.is_gone() {
        return format!("{}: {}. Enter downloads it again.", e.name, e.holds());
    }
    if category && !library::means_uncategorised(&e.category) {
        format!(
            "{}: {}, in {}, {}",
            e.name,
            e.holds(),
            e.category,
            when(e.made)
        )
    } else {
        format!("{}: {}, {}", e.name, e.holds(), when(e.made))
    }
}

/// Fills the list box `lb` with `entries`, choosing the one at `path`, else
/// the one at `at`, else the last. `category`: say each one's category.
pub fn fill(lb: HWND, entries: &[Entry], path: Option<&Path>, at: usize, category: bool) {
    let lines: Vec<String> = entries.iter().map(|e| item_text(e, category)).collect();
    let i = path.and_then(|p| entries.iter().position(|e| e.path == p));
    fill_lines(lb, &lines, i.unwrap_or(at));
}

/// Fills the list box `lb` with `lines`, choosing the one at `at`, or the
/// last.
pub fn fill_lines(lb: HWND, lines: &[String], at: usize) {
    unsafe {
        SendMessageW(lb, LB_RESETCONTENT, None, None);
        for l in lines {
            let t = wide(l);
            SendMessageW(lb, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
        }
        if lines.is_empty() {
            return;
        }
        crate::choose::only(lb, at.min(lines.len() - 1));
    }
}

/// Puts `text` on the clipboard. False if Windows would not have it.
pub fn copy(owner: HWND, text: &str) -> bool {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let w = wide(text);
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            let g: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2).ok()?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            let _ = GlobalUnlock(g);
            // CF_UNICODETEXT; the clipboard owns the memory from here.
            SetClipboardData(13, Some(HANDLE(g.0))).ok()?;
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

/// Opens a web address in the default browser. False if Windows could not.
pub fn browse(url: &str) -> bool {
    let r = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from("open"),
            &HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// Which item of the list box is chosen: with several, the one with the
/// focus.
pub fn chosen(lb: HWND) -> Option<usize> {
    crate::choose::focused(lb)
}

/// Opens a file in the program Windows plays it with, or a playlist's
/// folder in File Explorer. What to say.
pub fn open(owner: HWND, e: &Entry) -> String {
    let r = unsafe {
        ShellExecuteW(
            Some(owner),
            &HSTRING::from("open"),
            &HSTRING::from(e.path.as_os_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize <= 32 {
        message::problem(
            owner,
            &format!(
                "Windows could not open {}. If no program plays {} files on this computer, \
                 choose one in Windows Settings, Apps, Default apps.",
                e.name,
                e.path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_uppercase()
            ),
        );
        return "Not opened.".into();
    }
    if e.is_playlist() {
        format!("Opening the folder {} in File Explorer.", e.name)
    } else {
        format!("Opening {}.", e.name)
    }
}

/// File Explorer at the folder holding `path`, with `path` chosen in it.
pub fn show_in_explorer(path: &Path) {
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(path.as_os_str()));
        if item.is_null() {
            open_folder(path.parent().unwrap_or(path));
            return;
        }
        if SHOpenFolderAndSelectItems(item, None, 0).is_err() {
            open_folder(path.parent().unwrap_or(path));
        }
        ILFree(Some(item));
    }
}

/// File Explorer at `folder`.
pub fn open_folder(folder: &Path) {
    unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from("open"),
            &HSTRING::from(folder.as_os_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Asks for a new name, and renames the download. The new path and what to
/// say, or None when the user cancelled or was told why nothing changed.
pub fn rename(owner: HWND, e: &Entry) -> Option<(std::path::PathBuf, String)> {
    let (title, label) = if e.is_playlist() {
        (
            "Rename the playlist's folder - VidFetch",
            "&New name for the playlist's folder:",
        )
    } else {
        (
            "Rename the download - VidFetch",
            "&New name for the file, without its ending such as .mp4:",
        )
    };
    let typed = crate::namebox::ask(owner, title, label, &e.name, library::bad_name)?;
    match library::rename(e, &typed) {
        Ok(path) => Some((path, format!("Renamed to {typed}."))),
        Err(why) => {
            message::problem(owner, &why);
            None
        }
    }
}

/// Asks, then moves the downloads to the Recycle Bin; what to say. Those
/// whose files have gone only come off the list, which the caller does. False
/// if the user kept them.
pub fn delete(owner: HWND, all: &[Entry]) -> (bool, String) {
    let here: Vec<&Entry> = all.iter().filter(|e| !e.is_gone()).collect();
    let named = |e: &Entry| {
        if e.is_playlist() {
            format!("the playlist {}, with everything in it", e.name)
        } else {
            let file = e.path.file_name().unwrap_or_default();
            file.to_string_lossy().into_owned()
        }
    };
    let what = match here.as_slice() {
        [] => return (true, String::new()),
        [e] if e.is_playlist() => format!(
            "Move the folder of {} to the Recycle Bin? It can be restored from there.",
            named(e)
        ),
        [e] => format!(
            "Move {} to the Recycle Bin? It can be restored from there.",
            named(e)
        ),
        es => format!(
            "Move these {} downloads to the Recycle Bin? They can be restored from there.\n\n{}",
            es.len(),
            es.iter()
                .map(|e| named(e))
                .collect::<Vec<String>>()
                .join("\n")
        ),
    };
    if !message::ask(owner, &what, "&Delete", "&Keep", false) {
        return (false, "Nothing was deleted.".into());
    }
    // Each path ends with a null, and the list with another. A file's
    // captions go with it.
    let mut from = Vec::new();
    for e in &here {
        from.extend(wide(&e.path.display().to_string()));
        if !e.is_playlist() {
            for c in library::captions_of(&e.path) {
                from.extend(wide(&c.display().to_string()));
            }
        }
    }
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    unsafe {
        SHFileOperationW(&mut op);
    }
    // What is still there says what went wrong, whatever Windows answered.
    let left: Vec<&str> = here
        .iter()
        .filter(|e| e.path.exists())
        .map(|e| e.name.as_str())
        .collect();
    if !left.is_empty() {
        message::problem(
            owner,
            &format!(
                "Not moved to the Recycle Bin: {}. It may be open in another program, such as a \
                 media player: close that and try again.",
                left.join("; ")
            ),
        );
    }
    let said = match (here.len() - left.len(), here.as_slice()) {
        (0, _) => "Nothing was deleted.".into(),
        (1, [e]) => format!("{} was moved to the Recycle Bin.", e.name),
        (1, _) => "1 download was moved to the Recycle Bin.".into(),
        (n, _) => format!("{n} downloads were moved to the Recycle Bin."),
    };
    (true, said)
}

/// A context menu of `items` (a command and its words; 0 for a line), the
/// first in bold as what Enter does, at the mouse or, from the keyboard,
/// under the chosen download. The command chosen, or None.
pub fn context_menu(
    owner: HWND,
    lb: HWND,
    at_mouse: Option<(i32, i32)>,
    items: &[(i32, &str)],
) -> Option<i32> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (id, text) in items {
            if *id == 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            } else {
                let t = wide(text);
                let _ = AppendMenuW(menu, MF_STRING, *id as usize, PCWSTR(t.as_ptr()));
            }
        }
        let _ = SetMenuDefaultItem(menu, items[0].0 as u32, 0);
        let (x, y) = match at_mouse {
            Some(p) => p,
            None => {
                let mut r = RECT::default();
                let i = chosen(lb).unwrap_or(0);
                SendMessageW(
                    lb,
                    LB_GETITEMRECT,
                    Some(WPARAM(i)),
                    Some(LPARAM(&mut r as *mut _ as isize)),
                );
                let mut p = POINT {
                    x: r.left + 16,
                    y: r.bottom,
                };
                let _ = ClientToScreen(lb, &mut p);
                (p.x, p.y)
            }
        };
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            x,
            y,
            None,
            owner,
            None,
        );
        let _ = DestroyMenu(menu);
        (id.0 != 0).then_some(id.0)
    }
}
