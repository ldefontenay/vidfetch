//! The main window: a modeless dialog from the IDD_MAIN template, so every
//! control is a real Win32 control that a screen reader already knows. Video
//! Scribe's main window, without the describing.
//!
//! Its list shows the downloads, or a playlist's videos; the Category box
//! picks the category (category.rs). What comes from YouTube has a window of
//! its own (online.rs).

mod category;
mod online;

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, IsWindowEnabled, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_ESCAPE,
    VK_F2, VK_MENU, VK_OEM_COMMA, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::channels;
use crate::choose;
use crate::config::{Config, FORMATS, QUALITIES};
use crate::downloads;
use crate::job::{self, Event};
use crate::library::{self, Kind};
use crate::listen;
use crate::message;
use crate::queue::{self, Queued};
use crate::wide;
use crate::ytdlp;

const IDD_MAIN: u16 = 100;
const IDC_CATEGORY: i32 = 1002;
const IDC_LIST_LABEL: i32 = 1003;
const IDC_STATUS: i32 = 1004;
const IDC_LIST: i32 = 1005;
const IDC_OPEN: i32 = 1006;
const IDC_ADD: i32 = 1009;
const IDC_RENAME: i32 = 1010;
const IDC_SHOW: i32 = 1011;
const IDC_DELETE: i32 = 1012;
const IDC_UPDATE: i32 = 1013;
const IDC_QUEUE: i32 = 1014;

const IDD_QUEUE: u16 = 109;
const IDC_Q_NOW: i32 = 1100;
const IDC_Q_LIST: i32 = 1101;
const IDC_Q_REMOVE: i32 = 1102;
const IDC_Q_ALL: i32 = 1103;

// Menu commands, in step with vidfetch.rc.
const IDM_FOLDER: i32 = 2002;
const IDM_EXPLORER: i32 = 2003;
const IDM_EXIT: i32 = 2004;
const IDM_UPDATE_YTDLP: i32 = 2005;
const IDM_STOP: i32 = 2011;
const IDM_QUEUE: i32 = 2014;
const IDM_CLEAR_QUEUE: i32 = 2015;
const IDM_BACK: i32 = 2016;
const IDM_EXTERNAL: i32 = 2017;
const IDM_DOWNLOAD: i32 = 2018;
const IDM_DESCRIBE: i32 = 2019;
const IDM_MOVE: i32 = 2020;
const IDM_SEARCH: i32 = 2040;
const IDM_NEW_VIDEOS: i32 = 2041;
const IDM_CHANNELS: i32 = 2042;
const IDM_FOLLOW: i32 = 2043;
const IDM_UNFOLLOW: i32 = 2044;
const IDM_COPY: i32 = 2045;
const IDM_BROWSER: i32 = 2046;
const IDM_RELATED: i32 = 2055;
const IDM_COMMENTS: i32 = 2056;
const IDM_TRANSCRIPT: i32 = 2057;
const IDM_SEARCH_CHANNEL: i32 = 2058;
/// In the context menu of a video found online only.
const IDM_CHANNEL: i32 = 2047;
const IDM_NEW_CATEGORY: i32 = 2050;
const IDM_RENAME_CATEGORY: i32 = 2051;
const IDM_DELETE_CATEGORY: i32 = 2052;
const IDM_PLAY_NEXT: i32 = 2060;
const IDM_HOME: i32 = 2067;
/// The Playing menu's, in the order of `PLAYING`.
const IDM_P_WINDOW: i32 = 2080;
const PLAYING: [listen::Do; 8] = [
    listen::Do::Window,
    listen::Do::Pause,
    listen::Do::Stop,
    listen::Do::What,
    listen::Do::Next,
    listen::Do::Previous,
    listen::Do::Quieter,
    listen::Do::Louder,
];
const IDM_HISTORY: i32 = 2048;
const IDM_CAPTIONS_TEXT: i32 = 2049;
const IDM_ADD: i32 = 2023;
const IDM_RENAME: i32 = 2024;
const IDM_DELETE: i32 = 2025;
const IDM_SHOW: i32 = 2026;
const IDM_OPEN: i32 = 2027;
const IDM_UPDATE: i32 = 2028;
const IDM_HELP: i32 = 2030;
const IDM_ABOUT: i32 = 2031;
// The first number of each list of choices, filled in as its menu opens.
const IDM_FORMAT: i32 = 2100;
const IDM_QUALITY: i32 = 2200;
const IDM_SPEED: i32 = 2300;

// Where each menu sits, in step with vidfetch.rc.
const OPTIONS_MENU: i32 = 5;
const FORMAT_MENU: i32 = 0;
const QUALITY_MENU: i32 = 1;
const SPEED_MENU: i32 = 2;

/// The speeds the Options menu and window offer.
pub const SPEEDS: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

const EM_SETSEL: u32 = 0x00B1;
const EM_SCROLLCARET: u32 = 0x00B7;
const EN_SETFOCUS: u32 = 0x0100;
const LBN_SELCHANGE: u32 = 1;
const CBN_SELCHANGE: u32 = 1;
const LBN_DBLCLK: u32 = 2;

const WM_WELCOME: u32 = WM_APP + 13;
/// A window in front of this one has closed: do what was waiting for that.
const WM_SETTLE: u32 = WM_APP + 14;
/// Offer what was left in the queue when VidFetch last closed.
const WM_RESUME: u32 = WM_APP + 15;
/// VidFetch has come to the front with a web address newly copied.
const WM_OFFER: u32 = WM_APP + 16;
/// A YouTube link, copied or from the hotkey, is waiting to play.
const WM_PLAY_LINK: u32 = WM_APP + 30;
/// What the look for a newer version found: a boxed `(asked, answer)`.
const WM_NEWER: u32 = WM_APP + 17;
/// A newer VidFetch has been fetched and put in place, or could not be.
const WM_INSTALLED: u32 = WM_APP + 31;
/// What is said a moment after start, once the first window has been read.
const START_NOTE_TIMER: usize = 31;
const START_NOTE_MS: u32 = 2500;
/// VidFetch has started, and what it says first is done: open YouTube home.
const WM_HOME: u32 = WM_APP + 18;
const IDM_IMPORT: i32 = 2063;
const IDM_BACKUP: i32 = 2064;
const IDM_DENO: i32 = 2065;
const IDM_NEWER: i32 = 2066;
const IDM_OPTIONS: i32 = 2073;
const IDM_REPORT: i32 = 2074;
const IDM_CHOOSE_ALL: i32 = 2075;
/// Where VidFetch's releases are.
const RELEASES: &str = "https://github.com/ldefontenay/vidfetch/releases";

thread_local! {
    /// While set, `say` only shows: a window in front says it instead.
    static HUSH: Cell<bool> = const { Cell::new(false) };
}

const WELCOME: &str = "Welcome to VidFetch, an accessible interface for YouTube, which can also \
    download from many other video sites.\n\nWhen you close this message, VidFetch opens on \
    YouTube home, a short list of places to go: search, new videos from the channels you follow, \
    your channels, recently played, a web address, and your downloads. Use the arrow keys to move \
    through the list, and press Enter to open an item.\n\nThere is nothing else to install. \
    VidFetch uses a free program, yt-dlp, for downloading. If it is not already on your computer, \
    VidFetch will now download it in the background, about 24 megabytes, and tell you when it is \
    ready. You can explore in the meantime.\n\nIn any list of videos, press Enter to play one, or \
    Ctrl+D to download it. Backspace takes you back one step, as far as YouTube home. Escape \
    takes you to your downloads, and Backspace returns you to YouTube home.\n\nVidFetch downloads \
    only the sound unless you choose otherwise. To download video, or to change other settings, \
    press Ctrl+comma for Options.\n\nPress F1 at any time for the guide, which explains \
    everything step by step.";

thread_local! {
    /// The main window and the YouTube window, while that is open over it.
    static OVER_MAIN: std::cell::Cell<Option<(HWND, HWND)>> = const { std::cell::Cell::new(None) };
}

struct App {
    cfg: Config,
    /// No settings file yet: say hello and explain.
    welcome: bool,
    /// Started by an update of itself, which is said.
    updated: bool,
    /// Said a moment after start: the update, or a hotkey another program
    /// has. Said, not shown, so it does not stand in the way each time.
    start_note: Vec<String>,
    /// The job running now, by its stop flag.
    job: Option<Arc<AtomicBool>>,
    /// What the job running now is, unless it is updating yt-dlp.
    current: Option<Queued>,
    /// What waits its turn, next first.
    queue: VecDeque<Queued>,
    /// The job running now came from the queue: its steps are shown, not
    /// said, as the user is busy with something else by then.
    quiet: bool,
    /// What went wrong and what was reported, kept to show together when the
    /// queue is done and no other window is in front.
    problems: Vec<String>,
    reports: Vec<String>,
    /// A download failed with the installed yt-dlp, which may be old: VidFetch
    /// offers its own once the problem has been read, once a session.
    offer_own: bool,
    offered_own: bool,
    /// A download has ended and the queue is done: focus goes to the list when
    /// no other window is in front.
    ending: bool,
    /// The queue's window, while it is open.
    queue_window: Option<HWND>,
    /// What was left in the queue when VidFetch last closed, to offer again.
    resume: Vec<Queued>,
    /// The playlist folder whose videos the list shows, instead of all
    /// downloads (milestone 2 test, section 5).
    inside: Option<PathBuf>,
    /// The downloads in the list, most recent first, or a playlist's videos
    /// in its order.
    entries: Vec<library::Entry>,
    /// The file or folder to choose in the list next time it is filled.
    select: Option<PathBuf>,
    /// The main window, for the YouTube window to reach.
    main: Option<HWND>,
    /// The YouTube window, while it is open.
    browse: Option<HWND>,
    /// The lists the YouTube window shows, the last on top; Backspace goes back
    /// one at a time.
    online: Vec<online::Online>,
    /// The sounds' addresses found lately, by video.
    sounds: online::Sounds,
    /// The clipboard's number when VidFetch last looked at it, so a copy is
    /// offered only once.
    clip_seen: u32,
    /// The hotkey that plays a copied link, while it is held.
    play_key: Option<crate::hotkey::Registration>,
    /// A YouTube link waiting to play.
    link: Option<String>,
    /// The YouTube channels followed.
    channels: Vec<channels::Channel>,
    /// What is being looked up online now: its number, to know its answer,
    /// and its stop flag.
    lookup: Option<(u64, Arc<AtomicBool>)>,
    next_lookup: u64,
    /// The lookup asked for in the Play window, by its number: closing that
    /// window stops it.
    play_lookup: Option<u64>,
    /// What was searched for last, to start the next search from.
    last_search: crate::youtube::Query,
    /// Downloads moved into Uncategorised as VidFetch started, to say so.
    tidied: usize,
}

pub fn run(cfg: Config, welcome: bool, updated: bool) {
    ytdlp::prefer_installed(cfg.installed_ytdlp);
    listen::lower_to(cfg.lower.then_some(cfg.lower_to));
    let app = Box::new(App {
        cfg,
        welcome,
        updated,
        start_note: Vec::new(),
        job: None,
        current: None,
        queue: VecDeque::new(),
        quiet: false,
        problems: Vec::new(),
        reports: Vec::new(),
        offer_own: false,
        offered_own: false,
        ending: false,
        queue_window: None,
        resume: queue::load(),
        inside: None,
        entries: Vec::new(),
        select: None,
        main: None,
        browse: None,
        online: Vec::new(),
        sounds: Default::default(),
        clip_seen: 0,
        play_key: None,
        link: None,
        channels: channels::load(),
        lookup: None,
        next_lookup: 0,
        play_lookup: None,
        last_search: Default::default(),
        tidied: 0,
    });
    let mut app = app;
    app.tidied = category::tidy(&mut app);
    let hwnd = unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        match CreateDialogParamW(
            Some(instance.into()),
            PCWSTR(IDD_MAIN as usize as *const u16),
            None,
            Some(dialog_proc),
            LPARAM(Box::into_raw(app) as isize),
        ) {
            Ok(h) => h,
            Err(_) => return,
        }
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    let mut msg = MSG::default();
    loop {
        // Zero is WM_QUIT and -1 an error; as_bool would spin forever on -1.
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        if listen::dialog_message(&msg) {
            continue;
        }
        // Alt+T on the Status box already: say it again, every time. Left to
        // the dialog, the third press said nothing (milestone 2 test, 5.3).
        if msg.message == WM_SYSKEYDOWN && msg.wParam.0 as u8 == b'T' {
            let status = unsafe { GetDlgItem(Some(hwnd), IDC_STATUS) };
            if status.is_ok_and(|s| unsafe { GetFocus() } == s) {
                crate::announce::say(hwnd, &get_text(hwnd, IDC_STATUS));
                continue;
            }
        }
        // The menus' shortcuts, for this window only: the other windows are
        // modal and run their own loops.
        if msg.message == WM_KEYDOWN {
            if let Some(id) = shortcut(msg.wParam.0 as u16) {
                unsafe {
                    SendMessageW(hwnd, WM_COMMAND, Some(WPARAM(id as usize)), None);
                }
                continue;
            }
        }
        // The whole keyboard behaviour of the window: Tab, Enter for the
        // default button, Escape, mnemonics.
        if unsafe { IsDialogMessageW(hwnd, &msg) }.as_bool() {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe fn app<'a>(hwnd: HWND) -> Option<&'a mut App> {
    (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App).as_mut()
}

unsafe extern "system" fn dialog_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            if let Some(app) = app(hwnd) {
                app.main = Some(hwnd);
                choose::watch(list(hwnd), IDM_COPY);
                category::fill(hwnd, app);
                name_list(hwnd, app);
                refresh(hwnd, app);
                let mut ready = match app.entries.len() {
                    0 => "Ready. You have no downloads yet. Press Ctrl+N to download a video or a \
                        playlist."
                        .to_string(),
                    1 => "Ready. 1 download. Press Enter to play it, or Ctrl+N for a new \
                        download."
                        .to_string(),
                    n => format!(
                        "Ready. {n} downloads. Press Enter to play a download or open a playlist, \
                         or Ctrl+N for a new download."
                    ),
                };
                if app.cfg.category.is_some() {
                    ready = format!("Showing {}. {ready}", category::shown(app));
                }
                if app.tidied > 0 {
                    ready = format!(
                        "{ready} VidFetch now organises downloads in categories, so your {} were \
                         moved to Uncategorised.",
                        count(app.tidied)
                    );
                }
                let _ = windows::Win32::System::DataExchange::AddClipboardFormatListener(hwnd);
                if app.updated {
                    app.start_note.push(format!(
                        "VidFetch has been updated to version {}.",
                        env!("CARGO_PKG_VERSION")
                    ));
                }
                if let Some(why) = claim_hotkey(hwnd, app) {
                    ready = format!("{ready} {why}");
                    app.start_note.push(why);
                }
                if !app.start_note.is_empty() {
                    SetTimer(Some(hwnd), START_NOTE_TIMER, START_NOTE_MS, None);
                }
                // For checking a window with the accessibility probe, which
                // cannot open menus: VF_PROBE=options opens that one at start.
                // VF_PROBE=play plays the first download, and leave does so and
                // leaves it playing.
                let probe: &[i32] = match std::env::var("VF_PROBE").as_deref() {
                    Ok("options") => &[IDM_OPTIONS],
                    Ok("play") => &[IDM_OPEN],
                    Ok("leave") => &[IDM_OPEN, IDM_P_WINDOW],
                    _ => &[],
                };
                #[cfg(debug_assertions)]
                if probe.is_empty() && std::env::var_os("VF_PROBE").is_some() {
                    SetTimer(Some(hwnd), PROBE_TIMER, 1500, None);
                }
                for id in probe {
                    let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(*id as usize), LPARAM(0));
                }
                set_text(hwnd, IDC_STATUS, &ready);
                focus(hwnd, IDC_LIST);
            }
            if app(hwnd).is_some_and(|a| a.welcome) {
                let _ = PostMessageW(Some(hwnd), WM_WELCOME, WPARAM(0), LPARAM(0));
            }
            if let Some(a) = app(hwnd).filter(|a| !a.welcome) {
                let now = crate::youtube::now();
                if now - a.cfg.looked_for_newer > 7 * 86_400 {
                    a.cfg.looked_for_newer = now;
                    a.cfg.save();
                    look_for_newer(hwnd, false);
                }
            }
            if app(hwnd).is_some_and(|a| !a.resume.is_empty()) {
                let _ = PostMessageW(Some(hwnd), WM_RESUME, WPARAM(0), LPARAM(0));
            } else if app(hwnd).is_some_and(|a| !a.welcome) {
                // Otherwise after the welcome, or after the queue is offered:
                // a message box there would let it in underneath.
                let _ = PostMessageW(Some(hwnd), WM_HOME, WPARAM(0), LPARAM(0));
            }
            0 // zero: we set the focus ourselves
        }
        WM_RESUME => {
            if let Some(app) = app(hwnd) {
                resume(hwnd, app);
            }
            let _ = PostMessageW(Some(hwnd), WM_HOME, WPARAM(0), LPARAM(0));
            1
        }
        WM_HOME => {
            if let Some(app) = app(hwnd) {
                set_up(hwnd, app);
            }
            if let Some(app) = app(hwnd) {
                if app.cfg.start_home && app.browse.is_none() && IsWindowEnabled(hwnd).as_bool() {
                    online::home(hwnd, app);
                }
            }
            1
        }
        online::WM_FOUND => {
            if let Some(app) = app(hwnd) {
                online::found(hwnd, app, lparam);
            }
            1
        }
        queue::WM_TITLE => {
            let (id, title) = queue::take_title(lparam);
            if let Some(app) = app(hwnd) {
                for q in app.current.iter_mut().chain(app.queue.iter_mut()) {
                    if q.id == id {
                        q.title = Some(title.clone());
                    }
                }
                refill_queue(app);
                save_queue(app);
            }
            1
        }
        WM_NEWER => {
            let (asked, answer) = *Box::from_raw(
                lparam.0 as *mut (bool, Result<Option<crate::newer::Release>, String>),
            );
            if let Some(app) = app(hwnd) {
                newer_found(hwnd, app, asked, answer);
            }
            1
        }
        WM_INSTALLED => {
            let (tag, done) =
                *Box::from_raw(lparam.0 as *mut (String, Result<Option<PathBuf>, String>));
            if let Some(app) = app(hwnd) {
                installed(hwnd, app, &tag, done);
            }
            1
        }
        listen::WM_PLAY_OVER => {
            let over = *Box::from_raw(lparam.0 as *mut listen::Over);
            if let Some(app) = app(hwnd) {
                play_over(hwnd, app, over);
            }
            1
        }
        listen::WM_PLAY_LEVEL => {
            if let Some(app) = app(hwnd) {
                app.cfg.lower_to = wparam.0 as u32;
                app.cfg.save();
            }
            1
        }
        crate::mediakeys::WM_MEDIA_KEY => {
            listen::media(wparam.0);
            1
        }
        WM_WELCOME => {
            message::welcome(hwnd, WELCOME);
            if let Some(app) = app(hwnd) {
                // Written now, so the welcome comes only once.
                app.cfg.save();
            }
            focus(hwnd, IDC_LIST);
            let _ = PostMessageW(Some(hwnd), WM_HOME, WPARAM(0), LPARAM(0));
            1
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let Some(app) = app(hwnd) else { return 0 };
            match (id, code) {
                (IDC_STATUS, EN_SETFOCUS) => caret_to_start(hwnd, IDC_STATUS),
                (IDC_CATEGORY, CBN_SELCHANGE) => category::chosen(hwnd, app),
                (IDC_CATEGORY, _) => return 0,
                (IDC_LIST, LBN_DBLCLK) => {
                    command(hwnd, app, IDM_OPEN);
                }
                (IDC_LIST, LBN_SELCHANGE) => {
                    name_enter(hwnd, app);
                    return 0;
                }
                (IDC_LIST, _) => return 0,
                // The buttons do what their menu items do. Enter is Play
                // anywhere it is the default.
                (IDC_OPEN, _) => {
                    command(hwnd, app, IDM_OPEN);
                }
                (id, _) if id == IDOK.0 => {
                    command(hwnd, app, IDM_OPEN);
                }
                (IDC_ADD, _) => {
                    command(hwnd, app, IDM_ADD);
                }
                (IDC_UPDATE, _) => {
                    command(hwnd, app, IDM_UPDATE);
                }
                (IDC_QUEUE, _) => {
                    command(hwnd, app, IDM_QUEUE);
                }
                (IDC_RENAME, _) => {
                    command(hwnd, app, IDM_RENAME);
                }
                (IDC_SHOW, _) => {
                    command(hwnd, app, IDM_SHOW);
                }
                (IDC_DELETE, _) => {
                    command(hwnd, app, IDM_DELETE);
                }
                (id, _) if id == IDCANCEL.0 => escape(hwnd),
                // Menus and shortcuts: code 0 or 1, no control.
                (id, 0 | 1) if lparam.0 == 0 => {
                    if !command(hwnd, app, id) {
                        return 0;
                    }
                }
                _ => return 0,
            }
            1
        }
        // Delete in the list (LBS_WANTKEYBOARDINPUT), and Backspace out of a
        // playlist's videos; F2 is a shortcut everywhere in the window.
        WM_VKEYTOITEM => {
            let key = (wparam.0 & 0xFFFF) as u16;
            let Some(app) = app(hwnd) else { return -1 };
            if key == VK_DELETE.0 {
                command(hwnd, app, IDM_DELETE);
            } else if key == VK_BACK.0 {
                command(hwnd, app, IDM_BACK);
            } else {
                return -1;
            }
            -2
        }
        // Shift+F10, the Applications key or a right click on the list, or on
        // the Category box.
        WM_CONTEXTMENU => {
            let from = HWND(wparam.0 as *mut _);
            if GetDlgItem(Some(hwnd), IDC_CATEGORY).is_ok_and(|c| c == from) {
                if let Some(app) = app(hwnd) {
                    category::context_menu(hwnd, app, from, lparam);
                }
                return 1;
            }
            if from != list(hwnd) {
                return 0;
            }
            if let Some(app) = app(hwnd) {
                context_menu(hwnd, app, lparam);
            }
            1
        }
        job::WM_JOB => {
            let event = job::take(lparam);
            if let Some(app) = app(hwnd) {
                job_event(hwnd, app, *event);
            }
            1
        }
        // A window in front has closed. Posted, as that window is still
        // closing at this point.
        WM_ENABLE => {
            if wparam.0 != 0 {
                let _ = PostMessageW(Some(hwnd), WM_SETTLE, WPARAM(0), LPARAM(0));
            }
            0
        }
        WM_SETTLE => {
            if let Some(app) = app(hwnd) {
                settle(hwnd, app);
            }
            1
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                if let Some(app) = app(hwnd) {
                    // A file deleted in File Explorer meanwhile (milestone 8
                    // test, 2.1). Only then, as a list filled again is read
                    // out again by NVDA.
                    if app.entries.iter().any(|e| e.is_file() && !e.path.exists()) {
                        refresh(hwnd, app);
                    }
                    copied(hwnd, app);
                }
            }
            0
        }
        WM_OFFER => {
            if let Some(app) = app(hwnd) {
                offer(hwnd, app);
            }
            1
        }
        WM_CLIPBOARDUPDATE => {
            if let Some(app) = app(hwnd) {
                link_copied(hwnd, app);
            }
            0
        }
        WM_HOTKEY if wparam.0 as i32 == crate::hotkey::PLAY_ID => {
            if let Some(app) = app(hwnd) {
                hotkey_pressed(hwnd, app);
            }
            0
        }
        WM_TIMER if wparam.0 == START_NOTE_TIMER => {
            let _ = KillTimer(Some(hwnd), START_NOTE_TIMER);
            if let Some(app) = app(hwnd) {
                let note = std::mem::take(&mut app.start_note).join(" ");
                crate::announce::say(front(hwnd, app), &note);
            }
            0
        }
        #[cfg(debug_assertions)]
        WM_TIMER if wparam.0 == PROBE_TIMER => {
            probe_step(hwnd);
            0
        }
        WM_PLAY_LINK => {
            if let Some(app) = app(hwnd) {
                play_waiting_link(hwnd, app);
            }
            1
        }
        WM_INITMENUPOPUP => {
            if let Some(app) = app(hwnd) {
                init_menu(hwnd, app, HMENU(wparam.0 as *mut _));
            }
            0
        }
        WM_HELP => {
            help(hwnd);
            1
        }
        WM_CLOSE => {
            // A multi-line edit turns Escape into WM_CLOSE on its dialog; only
            // Alt+F4 and the close button should end the app.
            if GetKeyState(VK_ESCAPE.0 as i32) < 0 {
                escape(hwnd);
                return 1;
            }
            if let Some(app) = app(hwnd) {
                let running = app.job.is_some() && app.current.is_some();
                let what = match (running, app.queue.len()) {
                    (false, 0) => None,
                    (true, 0) => Some("A download is in progress.".to_string()),
                    (true, n) => Some(format!(
                        "A download is in progress, with {} in the queue.",
                        count(n)
                    )),
                    (false, n) => Some(format!("{} in the queue.", count(n))),
                };
                if let Some(what) = what {
                    if !message::ask(
                        front(hwnd, app),
                        &format!(
                            "{what} Exit anyway? VidFetch will offer to resume when it next \
                             starts."
                        ),
                        "E&xit",
                        "&Keep downloading",
                        false,
                    ) {
                        return 1;
                    }
                }
                save_queue(app);
                // Where it was is remembered, and its speed.
                if let Some(speed) = listen::stop() {
                    app.cfg.speed = speed;
                }
                app.cfg.save();
                // yt-dlp ends with VidFetch in any case (ytdlp.rs, Job).
                if let Some(stop) = &app.job {
                    stop.store(true, Ordering::Relaxed);
                }
            }
            let _ = DestroyWindow(hwnd);
            1
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if ptr != 0 {
                drop(Box::from_raw(ptr as *mut App));
            }
            0
        }
        _ => 0,
    }
}

fn list(hwnd: HWND) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), IDC_LIST).unwrap_or_default() }
}

/// Fills the list again from the output folder, or from the playlist's folder
/// it shows, keeping the one chosen, or choosing the one a job just saved.
/// Several chosen stay chosen, whatever a job saved.
fn refresh(hwnd: HWND, app: &mut App) {
    let lb = list(hwnd);
    let at = downloads::chosen(lb);
    let mut several: Vec<PathBuf> = if choose::several(lb) {
        all_chosen(hwnd, app).into_iter().map(|e| e.path).collect()
    } else {
        Vec::new()
    };
    let here = at.and_then(|i| app.entries.get(i)).map(|e| e.path.clone());
    let select = app.select.take();
    // A playlist's folder gone from under it: back to all downloads.
    if app.inside.as_deref().is_some_and(|f| !f.is_dir()) {
        app.inside = None;
        name_list(hwnd, app);
    }
    app.entries = match &app.inside {
        Some(folder) => library::videos_in(folder),
        None => {
            let output = app.cfg.output_folder();
            let only = app.cfg.category.as_deref();
            let mut all = library::list_all(&output, only);
            if let Some(record) = Config::past_path() {
                all.extend(library::gone(&record, &output, only));
            }
            all
        }
    };
    // Those deleted are no longer chosen, nor is the one left alone.
    several.retain(|p| app.entries.iter().any(|e| e.path == *p));
    if several.len() < 2 {
        several.clear();
    }
    let path = select.filter(|_| several.is_empty()).or(here);
    let all = app.cfg.category.is_none() && app.inside.is_none();
    downloads::fill(lb, &app.entries, path.as_deref(), at.unwrap_or(0), all);
    for (i, e) in app.entries.iter().enumerate() {
        if several.contains(&e.path) {
            choose::too(lb, i);
        }
    }
    name_enter(hwnd, app);
}

/// Those in `gone` are about to leave the list: the focus goes to what takes
/// the place of the first of them, or, at the end, to the one before it.
fn stay_near(app: &mut App, gone: &[library::Entry]) {
    let paths: Vec<&PathBuf> = gone.iter().map(|e| &e.path).collect();
    app.select = neighbour(&app.entries, &paths).map(|e| e.path.clone());
}

fn neighbour<'a>(all: &'a [library::Entry], gone: &[&PathBuf]) -> Option<&'a library::Entry> {
    let stays = |e: &&library::Entry| !gone.contains(&&e.path);
    let first = all.iter().position(|e| !stays(&e))?;
    let after = all[first..].iter().find(stays);
    after.or_else(|| all[..first].last())
}

/// The list's label says which list it is: a screen reader reads it as the
/// list's name.
fn name_list(hwnd: HWND, app: &App) {
    let label = match &app.inside {
        Some(folder) => format!(
            "Do&wnloads in the playlist {}, in playlist order:",
            folder.file_name().unwrap_or_default().to_string_lossy()
        ),
        None => match &app.cfg.category {
            Some(c) => format!("Do&wnloads in {c}, most recent first:"),
            None => "Do&wnloads, most recent first:".to_string(),
        },
    };
    set_text(hwnd, IDC_LIST_LABEL, &label);
}

/// The Enter button says what Enter does to the one chosen.
fn name_enter(hwnd: HWND, app: &App) {
    let playlist = downloads::chosen(list(hwnd))
        .and_then(|i| app.entries.get(i))
        .is_some_and(|e| e.is_playlist());
    let text = if choose::several(list(hwnd)) {
        "&Play selected  Enter"
    } else if playlist {
        "O&pen playlist  Enter"
    } else if downloads::chosen(list(hwnd))
        .and_then(|i| app.entries.get(i))
        .is_some_and(|e| e.is_gone())
    {
        "Download a&gain  Enter"
    } else {
        "&Play  Enter"
    };
    if get_text(hwnd, IDC_OPEN) != text {
        set_text(hwnd, IDC_OPEN, text);
    }
}

/// The download chosen in the list; when there is none, that is said.
fn chosen(hwnd: HWND, app: &App) -> Option<library::Entry> {
    let e = downloads::chosen(list(hwnd))
        .and_then(|i| app.entries.get(i))
        .cloned();
    if e.is_none() {
        say(
            hwnd,
            if app.inside.is_some() {
                "This playlist's folder is empty. Press Backspace to return to all downloads."
            } else {
                "You have no downloads. Press Ctrl+N to download a video or a playlist."
            },
        );
    }
    e
}

/// Shows the videos of the playlist `e` in the list, in its order (milestone
/// 2 test, section 5). Backspace goes back.
fn open_playlist(hwnd: HWND, app: &mut App, e: &library::Entry) {
    app.inside = Some(e.path.clone());
    app.entries = library::videos_in(&e.path);
    name_list(hwnd, app);
    downloads::fill(list(hwnd), &app.entries, None, 0, false);
    name_enter(hwnd, app);
    let n = app.entries.len();
    let videos = if n == 1 {
        "1 video".to_string()
    } else {
        format!("{n} videos")
    };
    say(
        hwnd,
        &format!(
            "Playlist {}, {videos}. Press Enter to play one, or Backspace to return to all \
             downloads.",
            e.name
        ),
    );
    focus(hwnd, IDC_LIST);
}

/// Back from a playlist's videos to all downloads, on that playlist. False if
/// the list was showing all downloads already.
fn back(hwnd: HWND, app: &mut App) -> bool {
    let Some(folder) = app.inside.take() else {
        return false;
    };
    name_list(hwnd, app);
    app.select = Some(folder.clone());
    refresh(hwnd, app);
    say(
        hwnd,
        &format!(
            "All downloads. You are on the playlist {}.",
            folder.file_name().unwrap_or_default().to_string_lossy()
        ),
    );
    focus(hwnd, IDC_LIST);
    true
}

/// Escape always stops the download running, even while a playlist's videos
/// are shown; Backspace goes back (log entry 6, Q1).
fn escape(hwnd: HWND) {
    stop(hwnd);
}

/// A web address copied since VidFetch last looked, if offering them is on
/// (log entry 4, Q3: "Nice to have, but off by default"): offered once
/// VidFetch is in front, not while it is coming there.
fn copied(hwnd: HWND, app: &mut App) {
    let seq = unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    if !app.cfg.offer_copied || seq == app.clip_seen || !in_front(hwnd) {
        return;
    }
    app.clip_seen = seq;
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_OFFER, WPARAM(0), LPARAM(0));
    }
}

// ------------------------------------------------- YouTube links from elsewhere

/// Claims the hotkey that plays a copied link, if it is used, letting go of
/// any held before; why not, if another program has it.
fn claim_hotkey(hwnd: HWND, app: &mut App) -> Option<String> {
    app.play_key = None;
    if !app.cfg.use_play_hotkey {
        return None;
    }
    match app.cfg.play_hotkey.register(hwnd, crate::hotkey::PLAY_ID) {
        Ok(r) => {
            app.play_key = Some(r);
            None
        }
        Err(_) => Some(format!(
            "The hotkey {} is not available, because another program is using it. You can choose \
             a different one in Options, Ctrl+comma.",
            app.cfg.play_hotkey
        )),
    }
}

#[cfg(debug_assertions)]
const PROBE_TIMER: usize = 79;

/// For checking VidFetch without a person at it, in debug builds only:
/// VF_PROBE is a list of command numbers, done one at a time in the window in
/// front, a second and a half apart; what each left is printed. 0 only
/// waits; k and a number is that key with Ctrl in the Play window; x and y
/// answer the window in front with Escape and Enter; c and a number chooses
/// that row of the list too, or not, as Ctrl+Space does.
#[cfg(debug_assertions)]
fn probe_step(hwnd: HWND) {
    thread_local! {
        static AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    let title = |w: HWND| {
        let mut t = [0u16; 200];
        let n = unsafe { GetWindowTextW(w, &mut t) }.max(0) as usize;
        String::from_utf16_lossy(&t[..n])
    };
    let front = unsafe { app(hwnd) }.map_or(hwnd, |a| front(hwnd, a));
    println!(
        "  in {:?}, active {:?}, enabled {}, open {}, sound at {}%, list at {:?}, status: {}",
        title(front),
        title(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() }),
        in_front(front),
        listen::is_open(),
        crate::player::CEILING.load(std::sync::atomic::Ordering::Relaxed),
        downloads::chosen(list(front)),
        get_text(behind(hwnd), IDC_STATUS)
    );
    let active = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
    for text in [1010, 1020, 1060].map(|id| get_text(active, id)) {
        if !text.is_empty() {
            println!("  text: {:?}", text.chars().take(200).collect::<String>());
        }
    }
    let at = AT.with(|a| a.replace(a.get() + 1));
    let ids = std::env::var("VF_PROBE").unwrap_or_default();
    let step = ids.split(',').nth(at).unwrap_or_default().trim();
    if let Some(row) = step.strip_prefix('c').and_then(|r| r.parse().ok()) {
        choose::focus_on(list(front), row);
        choose::toggle(list(front));
        println!("chosen: {:?}", choose::rows(list(front)));
        return;
    }
    if step == "x" || step == "y" {
        println!("{step} in {:?}", title(active));
        let id = if step == "x" { IDCANCEL } else { IDOK };
        // With the button named, as a press of it is: Enter alone never
        // answers yes to a question whose default is no.
        unsafe {
            let button = GetDlgItem(Some(active), id.0).unwrap_or_default();
            let (w, l) = (WPARAM(id.0 as usize), LPARAM(button.0 as isize));
            let _ = PostMessageW(Some(active), WM_COMMAND, w, l);
        }
        return;
    }
    if let Some(key) = step.strip_prefix('k').and_then(|k| k.parse().ok()) {
        println!("Ctrl and {key}");
        listen::probe_key(key);
        return;
    }
    match step.parse().ok() {
        Some(0) => println!("wait"),
        Some(id) => {
            println!("command {id}");
            let to = if playing(id).is_some() || listen::window().is_none() {
                behind(hwnd)
            } else {
                front
            };
            unsafe {
                let _ = PostMessageW(Some(to), WM_COMMAND, WPARAM(id as usize), LPARAM(0));
            }
        }
        None => unsafe {
            // As Alt+F4 does, in the YouTube window if that is open.
            let _ = KillTimer(Some(hwnd), PROBE_TIMER);
            let _ = PostMessageW(Some(behind(hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
    }
}

/// The VidFetch window the user is in: the Play window if shown, else the
/// YouTube window, else the main one. Questions belong to it.
fn front(hwnd: HWND, app: &App) -> HWND {
    listen::window().or(app.browse).or(app.main).unwrap_or(hwnd)
}

/// The window the Play window covers, or was left for: the YouTube window
/// while it is open, else the main one.
pub fn behind(main: HWND) -> HWND {
    unsafe { app(main) }.and_then(|a| a.browse).unwrap_or(main)
}

/// Kept in the Status box of the window behind, and said from the window the
/// user is in, which may be another over it.
pub fn say_behind(main: HWND, text: &str) {
    note_behind(main, text);
    let active = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
    crate::announce::say(
        if active.is_invalid() {
            behind(main)
        } else {
            active
        },
        text,
    );
}

/// Kept in that Status box, and not said.
pub fn note_behind(main: HWND, text: &str) {
    set_text(behind(main), IDC_STATUS, text);
}

/// What can be read about the video in the Play window.
#[derive(Clone, Copy, Debug)]
pub enum Read {
    Description,
    Comments,
    Transcript,
}

/// Fetches it for the video `id`, called `name`, asked for in the Play
/// window `play`.
pub fn read_playing(play: HWND, main: HWND, what: Read, id: String, name: String) {
    if let Some(app) = unsafe { app(main) } {
        online::read_playing(play, app, what, id, name);
    }
}

/// The Play window was closed, left with its sound playing, or went out of
/// sight.
fn play_over(hwnd: HWND, app: &mut App, over: listen::Over) {
    keep_speed(app, over.speed);
    if over.how == listen::How::Unseen {
        return;
    }
    if over.how == listen::How::Closed {
        online::stop_play_lookup(app);
        // Shown, not said: the Play window said it all.
        note_behind(
            hwnd,
            &format!(
                "Stopped playing {}. Next time, it will resume from this point.",
                over.name
            ),
        );
    }
    // Another may be playing already, such as a copied link.
    let behind = behind(hwnd);
    if listen::window().is_none() && in_front(behind) {
        focus(behind, IDC_LIST);
    }
}

/// Whether the window in front is one of VidFetch's own: what is copied
/// there, such as Copy link, is not played.
pub fn ours_in_front() -> bool {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == windows::Win32::System::Threading::GetCurrentProcessId()
    }
}

/// The YouTube address on the clipboard, if that is all it holds; with
/// `video`, only a video's.
fn youtube_on_clipboard(video: bool) -> Option<String> {
    let text = crate::addvideo::clipboard()?;
    let t = text.trim();
    let wanted = is_address(t) && ytdlp::is_youtube(t) && (!video || ytdlp::video_id(t).is_some());
    wanted.then(|| t.to_string())
}

/// Something was copied, in any program: a YouTube video's link plays at
/// once, in front, if Play YouTube links I copy is on (log entry 14, Q3a;
/// in front, not behind, from the milestone 12 test, section 4).
fn link_copied(hwnd: HWND, app: &mut App) {
    if !app.cfg.play_copied || ours_in_front() {
        return;
    }
    let seq = unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    if seq == app.clip_seen {
        return;
    }
    let Some(url) = youtube_on_clipboard(true) else {
        return;
    };
    // Played, so not offered again as VidFetch comes to the front.
    app.clip_seen = seq;
    come_forward(hwnd, app);
    play_link(hwnd, app, url);
}

/// VidFetch comes to the front, restored if minimised: the Play window if
/// open, else the YouTube window, else the main one. Returns that window.
/// A hotkey's press gives the right to take the front; a copy does not, so
/// for a moment VidFetch shares the input of the program in front, which
/// Windows then allows.
fn come_forward(hwnd: HWND, app: &App) -> HWND {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    let front = front(hwnd, app);
    unsafe {
        let _ = SetForegroundWindow(front);
        let other = GetForegroundWindow();
        if other != front {
            let theirs = GetWindowThreadProcessId(other, None);
            let ours = GetCurrentThreadId();
            if theirs != 0 && theirs != ours {
                let joined = AttachThreadInput(ours, theirs, true).as_bool();
                let _ = BringWindowToTop(front);
                let _ = SetForegroundWindow(front);
                if joined {
                    let _ = AttachThreadInput(ours, theirs, false);
                }
            }
        }
    }
    front
}

/// The hotkey, from any program: VidFetch comes to the front and plays the
/// YouTube link on the clipboard (log entry 14, Q3b).
fn hotkey_pressed(hwnd: HWND, app: &mut App) {
    let front = come_forward(hwnd, app);
    match youtube_on_clipboard(false) {
        Some(url) => {
            app.clip_seen =
                unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
            play_link(hwnd, app, url);
        }
        None => say(
            front,
            &format!(
                "There is no YouTube link on the clipboard. Copy a video's link, then press {}.",
                app.cfg.play_hotkey
            ),
        ),
    }
}

/// Plays `url` in a moment, in place of anything else.
fn play_link(hwnd: HWND, app: &mut App, url: String) {
    app.link = Some(url);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_PLAY_LINK, WPARAM(0), LPARAM(0));
    }
}

fn play_waiting_link(hwnd: HWND, app: &mut App) {
    let Some(url) = app.link.clone() else {
        return;
    };
    app.link = None;
    if listen::window().is_some() && !listen::is_asking() {
        if let Some(speed) = listen::stop() {
            keep_speed(app, speed);
        }
    }
    let owner = app.browse.unwrap_or(hwnd);
    if !in_front(owner) {
        say(
            owner,
            "The copied link could not be played, because a VidFetch window needs your attention. \
             Close it, then copy the link again.",
        );
        return;
    }
    online::listen_address(owner, app, url);
}

/// Options, All options: every setting, asked until the hotkey chosen can be
/// claimed, or the user cancels. Saved, then done.
fn options(hwnd: HWND, app: &mut App) {
    let main = app.main.unwrap_or(hwnd);
    // The Play window's speed is kept when that is left.
    if let Some(speed) = listen::speed() {
        app.cfg.speed = speed;
    }
    let mut start = app.cfg.clone();
    let mut at = crate::options::Start::Folder;
    let new = loop {
        let Some(new) = crate::options::ask(hwnd, &start, at) else {
            say(hwnd, "No options were changed.");
            focus(hwnd, IDC_LIST);
            return;
        };
        let (used, key) = (app.cfg.use_play_hotkey, app.cfg.play_hotkey);
        if (used, key) == (new.use_play_hotkey, new.play_hotkey) {
            break new;
        }
        app.cfg.use_play_hotkey = new.use_play_hotkey;
        app.cfg.play_hotkey = new.play_hotkey;
        if claim_hotkey(main, app).is_none() {
            break new;
        }
        message::problem(
            hwnd,
            &format!(
                "{} is already in use by another program. Please choose another hotkey, for \
                 example one with more modifiers.",
                new.play_hotkey
            ),
        );
        app.cfg.use_play_hotkey = used;
        app.cfg.play_hotkey = key;
        let _ = claim_hotkey(main, app);
        start = new;
        at = crate::options::Start::Hotkey;
    };
    let folder = (new.output_folder() != app.cfg.output_folder()).then(|| new.output_folder());
    let ytdlp_changed = new.installed_ytdlp != app.cfg.installed_ytdlp;
    // Downloads went on behind the window: only what it holds is taken.
    app.cfg = Config {
        output_folder: app.cfg.output_folder.clone(),
        category: app.cfg.category.clone(),
        looked_for_newer: app.cfg.looked_for_newer,
        offered_own: app.cfg.offered_own,
        ..new
    };
    app.cfg.save();
    ytdlp::prefer_installed(app.cfg.installed_ytdlp);
    listen::options(app.cfg.speed, app.cfg.cut_silence);
    listen::play_next(app.cfg.play_next);
    listen::lower_to(app.cfg.lower.then_some(app.cfg.lower_to));
    let mut said = "Options saved.".to_string();
    if let Some(folder) = folder {
        said = format!("{said} {}", use_folder(hwnd, app, folder));
    }
    if ytdlp_changed {
        let words = match (
            app.cfg.installed_ytdlp,
            ytdlp::installed().is_some(),
            ytdlp::own().is_some(),
        ) {
            (true, true, _) => {
                "VidFetch now uses your own installation of yt-dlp. You will need to keep it up \
                 to date yourself."
            }
            (true, false, _) => {
                "VidFetch could not find another installation of yt-dlp on this computer's path, \
                 so it will continue to use its own copy."
            }
            (false, _, true) => {
                "VidFetch now uses its own copy of yt-dlp, and will keep it up to \
                date."
            }
            (false, _, false) if app.job.is_none() => {
                app.job = Some(job::fetch_own(main));
                app.quiet = false;
                "VidFetch is downloading its own copy of yt-dlp."
            }
            (false, _, false) => {
                "A download is in progress. Once it has finished, choose Get or update yt-dlp in \
                 the File menu to install VidFetch's own copy."
            }
        };
        said = format!("{said} {words}");
    }
    say(hwnd, &said);
    focus(hwnd, IDC_LIST);
}

/// Whether `text` is one web address, and nothing else.
fn is_address(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("https://") || t.starts_with("http://"))
        && t.len() > 10
        && !t.contains(char::is_whitespace)
}

/// Offers it in the New download window, which can download it, listen to
/// it, or do nothing (milestone 5 test, 5.2).
fn offer(hwnd: HWND, app: &mut App) {
    let Some(url) = crate::addvideo::clipboard().filter(|t| is_address(t)) else {
        return;
    };
    if in_front(hwnd) {
        add(hwnd, app, &url);
    }
}

/// Keeps the speed the Play window was left at.
fn keep_speed(app: &mut App, speed: f64) {
    if (app.cfg.speed - speed).abs() > 0.001 {
        app.cfg.speed = speed;
        app.cfg.save();
    }
}

/// The captions saved beside a download, as text to read (log entry 3,
/// idea 8).
fn read_captions(hwnd: HWND, e: &library::Entry) {
    if e.is_playlist() {
        say(
            hwnd,
            "Captions apply to a single video. Press Enter to open the playlist, then select a \
             video.",
        );
        return;
    }
    let Some(file) = library::captions_of(&e.path).into_iter().next() else {
        say(
            hwnd,
            &format!(
                "No captions were saved for {}. To save captions with future downloads, turn on \
                 Save captions in Options, Ctrl+comma.",
                e.name
            ),
        );
        return;
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let cues = crate::captions::parse(&text);
    if cues.is_empty() {
        say(
            hwnd,
            &format!("The captions for {} could not be read.", e.name),
        );
        return;
    }
    message::captions(
        hwnd,
        &format!("{}\n\n{}", e.name, crate::captions::as_text(&cues)),
    );
    focus(hwnd, IDC_LIST);
}

/// Whether a download can be played: it is a file, and still there.
fn playable(e: &library::Entry) -> bool {
    e.is_file() && e.path.exists()
}

/// What the Play window needs for the download at `i` in `entries`.
fn file_track(entries: &[library::Entry], i: usize) -> listen::Track {
    let e = &entries[i];
    let key = crate::places::of_file(&e.path);
    crate::history::record(&key, &e.name);
    listen::Track {
        source: listen::Source::Ready(e.path.display().to_string()),
        name: e.name.clone(),
        key,
        video: library::video_of(Config::past_path().as_deref(), &e.path),
        page: None,
        file: Some(e.path.clone()),

        has_next: entries[i + 1..].iter().any(playable),
        has_previous: entries[..i].iter().any(playable),
        download: None,
    }
}

/// Plays the download at `at` in the list in the Play window, which goes on
/// to the next or previous one with Page Down and Page Up, skipping
/// playlists. It keeps its own copy of the list, which may show something
/// else once the window is left; until then the list follows, so Backspace
/// lands on the one last played.
fn play(hwnd: HWND, app: &mut App, at: usize) {
    play_from(hwnd, app, app.entries.clone(), at, false);
}

/// The same, among `entries`; `chosen`: the user chose just those, which play
/// one after another whether or not continuous play is on.
fn play_from(hwnd: HWND, app: &mut App, entries: Vec<library::Entry>, at: usize, chosen: bool) {
    let Some(e) = entries.get(at).filter(|e| e.is_file()) else {
        return;
    };
    if !chosen && listen::playing_now(&crate::places::of_file(&e.path)) {
        listen::back_to();
        return;
    }
    // Before its name goes in Recently played, which the last one's would
    // follow.
    listen::stop();
    let track = file_track(&entries, at);
    let mut at = at;
    let step = move |next: bool| -> Option<listen::Track> {
        let to = if next {
            (at + 1..entries.len()).find(|&i| playable(&entries[i]))
        } else {
            (0..at).rev().find(|&i| playable(&entries[i]))
        }?;
        at = to;
        follow(hwnd, &entries[to].path);
        Some(file_track(&entries, to))
    };
    listen::show(
        hwnd,
        listen::Listen {
            track,
            speed: app.cfg.speed,
            play_next: app.cfg.play_next || chosen,
            cut_silence: app.cfg.cut_silence,
            step: Some(Box::new(step)),
        },
    );
}

/// Chooses the download `path` in the list, as it plays now.
fn follow(hwnd: HWND, path: &Path) {
    if !listen::follows() {
        return;
    }
    let Some(app) = (unsafe { app(hwnd) }) else {
        return;
    };
    if let Some(i) = app.entries.iter().position(|e| e.path == path) {
        choose::go_to(list(hwnd), i);
        name_enter(hwnd, app);
    }
}

/// Whether what is left playing is the file `path`, or in the folder `path`:
/// it cannot be moved or deleted then, which is said.
fn being_played(hwnd: HWND, path: &Path) -> bool {
    let Some(name) = listen::playing_from(path) else {
        return false;
    };
    say(
        hwnd,
        &format!("{name} is playing. Please press Shift+F7 to stop it first."),
    );
    true
}

/// The running job is filling this playlist's folder, so it and its videos
/// must stay as they are; or it is playing.
fn busy_with(hwnd: HWND, app: &App, e: &library::Entry) -> bool {
    if being_played(hwnd, &e.path) {
        return true;
    }
    let folder = if e.is_playlist() {
        e.path.as_path()
    } else {
        match app.inside.as_deref() {
            Some(f) => f,
            None => return false,
        }
    };
    let here = |q: &Queued| q.into.as_deref() == Some(folder);
    if app.current.as_ref().is_some_and(here) {
        say(
            hwnd,
            "This playlist is being downloaded. Wait for the download to finish, or press Escape \
             to stop it.",
        );
        return true;
    }
    if app.queue.iter().any(here) {
        say(
            hwnd,
            "This playlist is in the queue to be updated. Please remove it from the queue first, \
             with Ctrl+Q.",
        );
        return true;
    }
    false
}

/// "1 download" or "3 downloads".
fn count(n: usize) -> String {
    if n == 1 {
        "1 download".to_string()
    } else {
        format!("{n} downloads")
    }
}

/// What is said about the queue after something else: nothing if it is empty.
fn more_waiting(app: &App) -> String {
    match app.queue.len() {
        0 => String::new(),
        n => format!(" {} more in the queue.", count(n)),
    }
}

/// No other window is in front of the main window. A modal one disables it.
fn in_front(hwnd: HWND) -> bool {
    unsafe { IsWindowEnabled(hwnd) }.as_bool()
}

/// Keeps the download running and those waiting for next time.
fn save_queue(app: &App) {
    queue::save(app.current.iter().chain(app.queue.iter()));
}

/// Offers what was left in the queue when VidFetch last closed: carry on, or
/// empty the queue (log entry 2, Q3).
fn resume(hwnd: HWND, app: &mut App) {
    let kept = std::mem::take(&mut app.resume);
    if kept.is_empty() {
        return;
    }
    let names: Vec<String> = kept.iter().map(|q| q.label()).collect();
    let empty = message::ask(
        hwnd,
        &format!(
            "When VidFetch last closed, {} had not finished:\n\n{}\n\nResume downloading, or \
             empty the queue?",
            count(kept.len()),
            names.join("\n")
        ),
        "&Empty the queue",
        "&Resume downloading",
        false,
    );
    if empty {
        queue::save(std::iter::empty());
        say(hwnd, "The queue has been emptied.");
        focus(hwnd, IDC_LIST);
        return;
    }
    for q in &kept {
        queue::fetch_title(hwnd, q);
    }
    app.queue = kept.into();
    if let Some(q) = app.queue.pop_front() {
        begin(hwnd, app, q, false);
    }
}

/// The context menu of the list, for the download chosen, or the one under
/// the mouse, or all of those chosen.
fn context_menu(hwnd: HWND, app: &mut App, at: LPARAM) {
    let lb = list(hwnd);
    let mouse = at_mouse(at);
    if let Some((x, y)) = mouse {
        choose::under(lb, x, y);
    }
    let inside = app.inside.is_some();
    let all = all_chosen(hwnd, app);
    let items = match all.as_slice() {
        [] => empty_menu(inside),
        [e] => {
            let video = e.is_file() && online::knows_video(e);
            let captions = e.is_file() && !library::captions_of(&e.path).is_empty();
            menu_for(e, inside, video, captions, !app.channels.is_empty())
        }
        _ => several_menu(inside),
    };
    if let Some(id) = downloads::context_menu(hwnd, lb, mouse, &items) {
        command(hwnd, app, id);
    }
}

/// Where the mouse was for a WM_CONTEXTMENU, or None from the keyboard.
fn at_mouse(at: LPARAM) -> Option<(i32, i32)> {
    let p = (
        (at.0 & 0xFFFF) as i16 as i32,
        ((at.0 >> 16) & 0xFFFF) as i16 as i32,
    );
    (p != (-1, -1)).then_some(p)
}

type Items = Vec<(i32, &'static str)>;

const CHOOSE_ALL: (i32, &str) = (IDM_CHOOSE_ALL, "Select &all\tCtrl+A");

/// With nothing in the list: where to go from there.
fn empty_menu(inside: bool) -> Items {
    let mut items = vec![
        (IDM_ADD, "&New download...\tCtrl+N"),
        (IDM_SEARCH, "&Search YouTube...\tCtrl+F"),
        (IDM_HOME, "YouTube &home\tCtrl+Y"),
    ];
    if inside {
        items.insert(0, (IDM_BACK, "&Back\tBackspace"));
    }
    items
}

/// With several chosen: what can be done to them all.
fn several_menu(inside: bool) -> Items {
    let mut items = vec![(IDM_OPEN, "&Play them, one after another\tEnter")];
    if !inside {
        items.push((IDM_MOVE, "Mo&ve them to category...\tCtrl+Shift+M"));
    }
    items.extend([
        (IDM_COPY, "Cop&y their web addresses\tCtrl+C"),
        (IDM_DELETE, "&Delete them...\tDelete"),
        (0, ""),
        CHOOSE_ALL,
    ]);
    if inside {
        items.push((IDM_BACK, "&Back\tBackspace"));
    }
    items
}

/// What can be done to the download `e`, whose YouTube video is known if
/// `video`; `inside`: among a playlist's videos.
fn menu_for(e: &library::Entry, inside: bool, video: bool, captions: bool, follows: bool) -> Items {
    let mut items = if e.is_gone() {
        vec![(IDM_OPEN, "&Download again\tEnter")]
    } else if e.is_playlist() {
        vec![
            (IDM_OPEN, "&Open playlist\tEnter"),
            (IDM_UPDATE, "&Update playlist\tCtrl+U"),
            (IDM_EXTERNAL, "Open folder in File &Explorer"),
        ]
    } else {
        vec![
            (IDM_OPEN, "&Play video\tEnter"),
            (IDM_EXTERNAL, "Open video using default &media player"),
        ]
    };
    if video {
        items.extend([
            (IDM_DESCRIBE, "Show d&escription\tCtrl+I"),
            (IDM_RELATED, "Related v&ideos\tCtrl+R"),
            (IDM_COMMENTS, "Comme&nts\tCtrl+K"),
            (IDM_TRANSCRIPT, "Tran&script\tCtrl+T"),
            (IDM_FOLLOW, "&Follow channel"),
        ]);
        if follows {
            items.push((IDM_UNFOLLOW, "&Unfollow channel..."));
        }
    }
    if captions {
        items.push((IDM_CAPTIONS_TEXT, "Show &captions"));
    }
    if video || e.is_playlist() {
        items.extend([
            (IDM_COPY, "Cop&y web address\tCtrl+C"),
            (IDM_BROWSER, "Open in bro&wser\tCtrl+O"),
        ]);
    }
    items.push((0, ""));
    if !e.is_gone() {
        if !inside {
            items.push((IDM_MOVE, "Mo&ve to category...\tCtrl+Shift+M"));
        }
        items.extend([
            (IDM_RENAME, "&Rename...\tF2"),
            (IDM_SHOW, "Show in file e&xplorer"),
            (IDM_DELETE, "&Delete...\tDelete"),
        ]);
    } else {
        items.push((IDM_DELETE, "Remo&ve from the list\tDelete"));
    }
    items.push(CHOOSE_ALL);
    if inside {
        items.extend([
            (0, ""),
            (IDM_UPDATE, "Upda&te this playlist\tCtrl+U"),
            (IDM_BACK, "&Back\tBackspace"),
        ]);
    }
    items
}

/// The downloads chosen, copied from the list, so that a question can come
/// between choosing them and acting on them.
fn all_chosen(hwnd: HWND, app: &App) -> Vec<library::Entry> {
    choose::rows(list(hwnd))
        .into_iter()
        .filter_map(|i| app.entries.get(i).cloned())
        .collect()
}

/// What acts on every download chosen, when several are; false for anything
/// else, which acts on the one with the focus.
fn on_several(hwnd: HWND, app: &mut App, id: i32) -> bool {
    if ![IDM_OPEN, IDM_DELETE, IDM_MOVE, IDM_COPY].contains(&id) || !choose::several(list(hwnd)) {
        return false;
    }
    let all = all_chosen(hwnd, app);
    match id {
        IDM_OPEN => {
            // A playlist's videos, in its order, in its place.
            let entries: Vec<library::Entry> = all
                .into_iter()
                .flat_map(|e| {
                    if e.is_playlist() {
                        library::videos_in(&e.path)
                    } else {
                        vec![e]
                    }
                })
                .collect();
            match entries.iter().position(playable) {
                Some(at) => play_from(hwnd, app, entries, at, true),
                None => say(
                    hwnd,
                    "None of the selected items is still on this computer.",
                ),
            }
        }
        IDM_DELETE => delete(hwnd, app, all),
        IDM_MOVE => category::move_chosen(hwnd, app),
        _ => {
            let urls: Vec<String> = all.iter().filter_map(online::address_of).collect();
            online::copy_several(hwnd, &urls, all.len());
        }
    }
    true
}

/// Asks, then moves the downloads to the Recycle Bin and takes those whose
/// files have gone off the list.
fn delete(hwnd: HWND, app: &mut App, all: Vec<library::Entry>) {
    if all.iter().any(|e| busy_with(hwnd, app, e)) {
        return;
    }
    online::learn_sources();
    let (done, mut said) = downloads::delete(hwnd, &all);
    if done {
        if let Some(record) = Config::past_path() {
            for e in all.iter().filter(|e| !e.is_playlist() && !e.path.exists()) {
                library::forget_file(&record, &e.path);
            }
        }
        let gone = all.iter().filter(|e| e.is_gone()).count();
        if gone > 0 {
            said = format!("{said} Removed {} from the list.", count(gone));
        }
    }
    if done {
        stay_near(app, &all);
    }
    refresh(hwnd, app);
    if app.entries.is_empty() {
        said += if app.inside.is_some() {
            " This playlist's folder is now empty. Press Backspace to return to all downloads."
        } else {
            " The list is now empty. Press Ctrl+N for a new download."
        };
    }
    say(hwnd, said.trim_start());
    focus(hwnd, IDC_LIST);
}

/// What applies to a download whose file has gone; true if `id` was one of
/// those commands.
fn gone_command(hwnd: HWND, app: &mut App, id: i32) -> bool {
    if ![
        IDM_OPEN,
        IDM_DELETE,
        IDM_RENAME,
        IDM_SHOW,
        IDM_MOVE,
        IDM_EXTERNAL,
        IDM_CAPTIONS_TEXT,
    ]
    .contains(&id)
    {
        return false;
    }
    // Deleted outside VidFetch since the list was filled: the list catches
    // up, and the command applies to what is really there.
    if let Some(stale) = downloads::chosen(list(hwnd))
        .and_then(|i| app.entries.get(i))
        .filter(|e| e.is_file() && !e.path.exists())
        .cloned()
    {
        app.select = Some(stale.path.clone());
        refresh(hwnd, app);
        let found = downloads::chosen(list(hwnd))
            .and_then(|i| app.entries.get(i))
            .is_some_and(|e| e.is_gone() && e.path == stale.path);
        if !found {
            say(
                hwnd,
                &format!("{} is no longer on this computer.", stale.name),
            );
            return true;
        }
    }
    let Some(e) = downloads::chosen(list(hwnd))
        .and_then(|i| app.entries.get(i))
        .filter(|e| e.is_gone())
        .cloned()
    else {
        return false;
    };
    match id {
        IDM_OPEN => online::download_gone_file(hwnd, &e.path, &e.name),
        IDM_DELETE => {
            online::learn_sources();
            if let Some(record) = Config::past_path() {
                library::forget_file(&record, &e.path);
            }
            refresh(hwnd, app);
            say(hwnd, &format!("Removed {} from the list.", e.name));
        }
        _ => say(
            hwnd,
            &format!(
                "{} is no longer on this computer. Press Enter to download it again, or Delete to \
                 remove it from the list.",
                e.name
            ),
        ),
    }
    true
}

/// Asks for a file of channels, and follows those not followed yet.
fn import_channels(hwnd: HWND, app: &mut App) {
    let Some(path) = pick_file(hwnd, "Import channels - VidFetch") else {
        say(hwnd, "Import cancelled.");
        return;
    };
    let found = crate::import::from_file(&path);
    if found.is_empty() {
        message::problem(
            hwnd,
            "No channels were found in that file. VidFetch can import the zip file from Google \
             Takeout or the subscriptions.csv file inside it, exports from FreeTube and NewPipe, \
             and OPML files.",
        );
        focus(hwnd, IDC_LIST);
        return;
    }
    let now = crate::youtube::now();
    let mut added = 0;
    for (id, name) in &found {
        if !app.channels.iter().any(|c| &c.id == id) {
            let mut c = crate::channels::Channel::named(id, name);
            c.looked = now;
            app.channels.push(c);
            added += 1;
        }
    }
    crate::channels::save(&app.channels);
    say(
        hwnd,
        &format!(
            "Added {added} of the {} channels in the file. You now follow {}. Press Ctrl+Shift+L \
             to list them.",
            found.len(),
            app.channels.len()
        ),
    );
    focus(hwnd, IDC_LIST);
}

/// Saves the channels followed where the user says.
fn backup_channels(hwnd: HWND, app: &mut App) {
    if app.channels.is_empty() {
        say(
            hwnd,
            "You are not following any channels yet, so there is nothing to back up.",
        );
        return;
    }
    let Some(path) = save_file(
        hwnd,
        "Save a backup of your channels - VidFetch",
        "VidFetch channels.json",
    ) else {
        say(hwnd, "Backup cancelled.");
        return;
    };
    match std::fs::write(&path, crate::import::backup(&app.channels)) {
        Ok(()) => say(
            hwnd,
            &format!(
                "Saved {} channels. To restore them, choose Import channels from a file in the \
                 File menu. NewPipe and FreeTube can also read this file.",
                app.channels.len()
            ),
        ),
        Err(e) => message::problem(hwnd, &format!("{} could not be saved: {e}", path.display())),
    }
    focus(hwnd, IDC_LIST);
}

/// Asks, then fetches Deno.
fn fetch_deno(hwnd: HWND, app: &mut App) {
    if app.job.is_some() {
        say(
            hwnd,
            "A download is in progress. Please try again once it has finished.",
        );
        return;
    }
    let question = if ytdlp::has_deno() {
        "Deno is already installed. Download the latest version?"
    } else {
        "Deno is a free program that helps yt-dlp to download from YouTube. VidFetch currently \
         works without it, but YouTube may require it in future. It takes up about 100 megabytes. \
         Download it from its official GitHub page?"
    };
    if !message::ask(hwnd, question, "&Download", "&Cancel", true) {
        say(hwnd, "Deno was not installed.");
        focus(hwnd, IDC_LIST);
        return;
    }
    app.job = Some(job::fetch_deno(app.main.unwrap_or(hwnd)));
    app.quiet = false;
    focus(hwnd, IDC_LIST);
}

/// Looks on GitHub for a newer VidFetch, on a thread; `asked`: the user
/// chose to, so the answer is said whatever it is.
fn look_for_newer(hwnd: HWND, asked: bool) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        let stop = AtomicBool::new(false);
        let answer = crate::newer::latest(&stop)
            .map(|r| r.filter(|r| crate::newer::is_newer(&r.tag, env!("CARGO_PKG_VERSION"))));
        let raw = Box::into_raw(Box::new((asked, answer)));
        unsafe {
            if PostMessageW(
                Some(HWND(to as *mut _)),
                WM_NEWER,
                WPARAM(0),
                LPARAM(raw as isize),
            )
            .is_err()
            {
                drop(Box::from_raw(raw));
            }
        }
    });
}

/// Says what was found; asked, offers to install it (log entry 14, Q2).
fn newer_found(
    hwnd: HWND,
    app: &mut App,
    asked: bool,
    answer: Result<Option<crate::newer::Release>, String>,
) {
    let release = match answer {
        Ok(Some(r)) if asked => r,
        Ok(Some(r)) => {
            say(
                hwnd,
                &format!(
                    "VidFetch {} is available. To install it, choose Check for a newer version in \
                     the Help menu.",
                    r.tag
                ),
            );
            return;
        }
        Ok(None) if asked => {
            say(hwnd, "You have the latest version of VidFetch.");
            return;
        }
        Err(_) if asked => {
            say(
                hwnd,
                "VidFetch could not check for a newer version, because GitHub could not be \
                 reached.",
            );
            return;
        }
        _ => return,
    };
    let tag = release.tag.clone();
    let front = front(hwnd, app);
    if app.job.is_some() || !app.queue.is_empty() {
        say(
            hwnd,
            &format!(
                "VidFetch {tag} is available. To install it, wait for your downloads to finish, \
                 then choose Check for a newer version again."
            ),
        );
        return;
    }
    if !in_front(front) {
        say(
            hwnd,
            &format!(
                "VidFetch {tag} is available. To install it, close the open window, then choose \
                 Check for a newer version again."
            ),
        );
        return;
    }
    let yes = message::ask(
        front,
        &format!(
            "VidFetch {tag} is available. You have version {}. Install it now? This takes a few \
             seconds, and VidFetch will then restart. Your settings, channels and downloads will \
             not be affected.",
            env!("CARGO_PKG_VERSION")
        ),
        "&Install now",
        "&Not now",
        true,
    );
    focus(front, IDC_LIST);
    if !yes {
        return;
    }
    say(hwnd, &format!("Downloading VidFetch {tag}. Please wait."));
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        let done = crate::newer::install(&release, &AtomicBool::new(false));
        let raw = Box::into_raw(Box::new((release.tag, done)));
        unsafe {
            if PostMessageW(
                Some(HWND(to as *mut _)),
                WM_INSTALLED,
                WPARAM(0),
                LPARAM(raw as isize),
            )
            .is_err()
            {
                drop(Box::from_raw(raw));
            }
        }
    });
}

/// The new VidFetch is in place: it is started, and this one closes. If it
/// could not be, says why and offers its page.
fn installed(hwnd: HWND, app: &mut App, tag: &str, done: Result<Option<PathBuf>, String>) {
    let why = match done.and_then(|exe| match exe {
        Some(exe) => crate::newer::restart(&exe),
        None => Err("it was stopped".into()),
    }) {
        Ok(()) => {
            app.cfg.save();
            save_queue(app);
            // Everything else is saved as it changes.
            std::process::exit(0);
        }
        Err(why) => why,
    };
    let front = front(hwnd, app);
    if message::ask(
        front,
        &format!(
            "VidFetch {tag} could not be installed: {why}. You can continue to use this version. \
             Open the download page in your browser, to install the new version yourself?"
        ),
        "&Open the page",
        "&Not now",
        true,
    ) && !downloads::browse(RELEASES)
    {
        say(hwnd, "Your browser could not be opened.");
    }
    focus(front, IDC_LIST);
}

/// A file to read, chosen in Windows' own window.
fn pick_file(owner: HWND, title: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let title = wide(title);
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        path.map(PathBuf::from)
    }
}

/// A file to write, chosen in Windows' own window, which asks before
/// replacing one.
fn save_file(owner: HWND, title: &str, suggested: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog};
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let title = wide(title);
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        let name = wide(suggested);
        let _ = dialog.SetFileName(PCWSTR(name.as_ptr()));
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        path.map(PathBuf::from)
    }
}

/// New download: the New download window, starting from `text`, then
/// downloading.
fn add(hwnd: HWND, app: &mut App, text: &str) {
    // A copy: a download ending behind this window also uses `app`.
    let busy = app.job.is_some();
    let mut cfg = app.cfg.clone();
    let categories = library::categories(&app.cfg.output_folder());
    let chosen = crate::addvideo::show(hwnd, &mut cfg, text, busy, &categories);
    let Some(app) = (unsafe { self::app(hwnd) }) else {
        return;
    };
    if cfg != app.cfg {
        app.cfg = cfg;
        app.cfg.save();
    }
    match chosen {
        Some(crate::addvideo::Chosen::Follow(url)) => online::follow_address(hwnd, app, url),
        Some(crate::addvideo::Chosen::Listen(url)) => online::listen_address(hwnd, app, url),
        Some(crate::addvideo::Chosen::Download { url, category }) => {
            let whole = ytdlp::is_youtube(&url)
                && ytdlp::video_id(&url).is_some()
                && ytdlp::list_id(&url).is_some_and(|l| !ytdlp::is_mix(&l))
                && message::ask(
                    hwnd,
                    "This video is part of a playlist. Download the whole playlist into a \
                     separate folder, or just this video?",
                    "The &whole playlist",
                    "Just this &video",
                    false,
                );
            if !whole && !download_again(hwnd, app, &url) {
                say(
                    hwnd,
                    if busy {
                        "Cancelled. Nothing was added to the queue."
                    } else {
                        "Download cancelled."
                    },
                );
                if !busy {
                    focus(hwnd, IDC_LIST);
                }
                return;
            }
            let folder = app.cfg.output_folder().join(category);
            submit_from(hwnd, app, url, whole, folder);
        }
        None => {
            say(
                hwnd,
                if busy {
                    "Cancelled. Nothing was added to the queue."
                } else {
                    "Download cancelled."
                },
            );
            if !busy {
                focus(hwnd, IDC_LIST);
            }
        }
    }
}

/// Downloads `url` as asked in `hwnd`, which may be the YouTube window: the
/// main window has the downloads, and what it says is said here.
fn submit_from(hwnd: HWND, app: &mut App, url: String, whole: bool, folder: PathBuf) {
    let main = app.main.unwrap_or(hwnd);
    if main == hwnd {
        submit(hwnd, app, url, whole, None, folder, None);
        return;
    }
    HUSH.with(|h| h.set(true));
    submit(main, app, url, whole, None, folder, None);
    HUSH.with(|h| h.set(false));
    say(hwnd, &get_text(main, IDC_STATUS));
    focus(hwnd, IDC_LIST);
}

/// This address is already saved at this format and quality, so a second copy
/// is asked about first, with Cancel the default (milestone 2 test, 3.6). True
/// to download it again; otherwise the copy there is chosen in the list. A
/// different format or quality just downloads (log entry 1, Q2).
fn download_again(hwnd: HWND, app: &mut App, url: &str) -> bool {
    let (Some(record), Some(key)) = (Config::past_path(), ytdlp::key(url)) else {
        return true;
    };
    let lines = job::past_lines(app.cfg.format, app.cfg.lines);
    let Some(file) = library::already(&record, &key, app.cfg.format.word(), lines) else {
        return true;
    };
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let again = message::ask(
        front(hwnd, app),
        &format!(
            "You have already downloaded this at the same quality, as {name}. Download it \
            again?"
        ),
        "&Download again",
        "&Cancel",
        false,
    );
    if !again && app.inside.is_none() {
        app.select = Some(file);
        refresh(app.main.unwrap_or(hwnd), app);
    }
    again
}

/// Downloads `url`, now or when its turn comes, as the options stand, into
/// `folder`, a category's; `whole` takes the whole playlist a video is in,
/// `into` is the playlist's folder when it is being updated, and `title` its
/// title if known.
fn submit(
    hwnd: HWND,
    app: &mut App,
    url: String,
    whole: bool,
    into: Option<PathBuf>,
    folder: PathBuf,
    title: Option<String>,
) {
    let settings = job::Settings {
        url,
        output_folder: folder,
        format: app.cfg.format,
        lines: app.cfg.lines,
        number: app.cfg.number,
        captions: app.cfg.captions,
        whole_list: whole,
    };
    let mut q = Queued::new(settings, into);
    q.title = title.filter(|t| !t.is_empty());
    queue::fetch_title(hwnd, &q);
    if app.job.is_none() {
        begin(hwnd, app, q, false);
        return;
    }
    if app.current.as_ref().is_some_and(|c| c.same_as(&q)) {
        say(hwnd, "This is already being downloaded.");
    } else if app.queue.iter().any(|w| w.same_as(&q)) {
        say(hwnd, "This is already in the queue.");
    } else {
        app.queue.push_back(q);
        let place = app.queue.len();
        refill_queue(app);
        save_queue(app);
        say(
            hwnd,
            &format!("Added to the queue at number {place}. Press Ctrl+Q to view the queue."),
        );
    }
}

/// Starts a download. `quiet`: it came from the queue, so nothing is said and
/// focus stays where it is.
fn begin(hwnd: HWND, app: &mut App, q: Queued, quiet: bool) {
    // The job takes its own copy; the queue's window and the checks above
    // want this one kept.
    app.job = Some(job::start(hwnd, q.settings()));
    app.quiet = quiet;
    app.ending = false;
    app.current = Some(q);
    refill_queue(app);
    save_queue(app);
    if quiet {
        set_text(hwnd, IDC_STATUS, "Starting the next download in the queue.");
    } else if app.browse.is_some() || listen::window().is_some() {
        // Said by the window in front, which stays there.
        say(
            hwnd,
            "Download started. It will continue if you close this window. To stop it, press \
             Escape in the main window.",
        );
    } else {
        say(hwnd, "Download started. Press Escape to stop it.");
        if in_front(hwnd) {
            focus(hwnd, IDC_STATUS);
        }
    }
}

/// A job has ended, or a window in front has closed: start what is waiting,
/// or, once all is done and nothing is in front, show what was kept to show.
fn settle(hwnd: HWND, app: &mut App) {
    if app.job.is_some() {
        return;
    }
    if !app.queue.is_empty() {
        if let Some(q) = app.queue.pop_front() {
            begin(hwnd, app, q, true);
        }
        return;
    }
    if !in_front(hwnd) {
        return;
    }
    let problems = std::mem::take(&mut app.problems);
    if !problems.is_empty() {
        message::problem(hwnd, &problems.join("\n\n"));
    }
    if std::mem::take(&mut app.offer_own) && !std::mem::replace(&mut app.offered_own, true) {
        offer_own(
            hwnd,
            app,
            "This download used your own installation of yt-dlp, which VidFetch does not update. \
             An outdated yt-dlp is the most common cause.",
        );
    }
    let reports = std::mem::take(&mut app.reports);
    if !reports.is_empty() {
        message::report(hwnd, &reports.join("\n\n"));
    }
    if std::mem::take(&mut app.ending) {
        focus(hwnd, IDC_LIST);
    }
}

/// Offers VidFetch's own yt-dlp in place of the one installed, after `why`,
/// and fetches it if the user agrees. The one installed is left alone.
fn offer_own(hwnd: HWND, app: &mut App, why: &str) {
    let owner = front(hwnd, app);
    if message::ask(
        owner,
        &format!(
            "{why} VidFetch can download its own copy instead, about 24 megabytes, and keep it up \
             to date. Your own installation will not be changed."
        ),
        "&Use VidFetch's own copy",
        "&Not now",
        true,
    ) {
        use_own(hwnd, app);
    }
    focus(owner, IDC_LIST);
}

/// As VidFetch starts: with no yt-dlp on this computer it is fetched, in the
/// background; with one installed that VidFetch does not look after, a copy
/// of its own is offered, once (milestone 13 test, 7.5).
fn set_up(hwnd: HWND, app: &mut App) {
    if ytdlp::find().is_none() {
        if app.job.is_none() {
            app.job = Some(job::fetch_first(hwnd));
            app.quiet = true;
        }
        return;
    }
    if ytdlp::own().is_some()
        || app.cfg.installed_ytdlp
        || app.cfg.offered_own
        || !in_front(front(hwnd, app))
    {
        return;
    }
    app.cfg.offered_own = true;
    app.cfg.save();
    offer_own(
        hwnd,
        app,
        "VidFetch uses yt-dlp for downloading, and you already have it installed. You would need \
         to keep it up to date yourself, as an outdated yt-dlp is the most common reason for a \
         download to fail.",
    );
}

/// From now on VidFetch's own yt-dlp is used, fetched if it is not here.
fn use_own(hwnd: HWND, app: &mut App) {
    app.cfg.installed_ytdlp = false;
    app.cfg.save();
    ytdlp::prefer_installed(false);
    if ytdlp::own().is_some() {
        say(
            hwnd,
            "VidFetch now uses its own copy of yt-dlp, and will keep it up to date. Your own \
             installation has not been changed.",
        );
    } else if app.job.is_none() {
        app.job = Some(job::fetch_own(app.main.unwrap_or(hwnd)));
        app.quiet = false;
    } else {
        say(
            hwnd,
            "A download is in progress. Once it has finished, choose Get or update yt-dlp in the \
             File menu again.",
        );
    }
}

/// The yt-dlp installed would not update itself: says why, and what can be
/// done instead (log entry 20, point 2).
fn refused(hwnd: HWND, app: &mut App, refusal: &ytdlp::Refusal) {
    let owner = front(hwnd, app);
    let how = match refusal.command {
        Some(_) => "was installed with pip, so only pip can update it.".to_string(),
        None => format!("cannot update itself. It reported: {}.", refusal.why),
    };
    let why = format!("The yt-dlp on this computer {how}");
    if !in_front(owner) {
        say(
            hwnd,
            &format!("{why} For your options, choose Get or update yt-dlp again."),
        );
        return;
    }
    let Some(command) = refusal.command else {
        offer_own(hwnd, app, &why);
        return;
    };
    match message::ask_three(
        owner,
        &format!(
            "{why} VidFetch can download its own copy instead, about 24 megabytes, and keep it up \
             to date. Your own installation will not be changed.\n\nAlternatively, you can copy \
             the update command and run it in a terminal:\n\n{command}"
        ),
        "&Use VidFetch's own copy",
        "&Copy the update command",
        "C&ancel",
    ) {
        message::Answer::Yes => use_own(hwnd, app),
        message::Answer::Other => {
            let said = if downloads::copy(owner, command) {
                "Copied. Paste it into a terminal, such as PowerShell, and press Enter."
            } else {
                "The clipboard is in use by another program. Please try again."
            };
            say(owner, said);
        }
        message::Answer::No => say(owner, "yt-dlp was not changed."),
    }
    focus(owner, IDC_LIST);
}

/// The job running now has ended; `focus_after`: focus goes to the list once
/// the queue is done too.
fn ended(hwnd: HWND, app: &mut App, focus_after: bool) {
    app.job = None;
    app.current = None;
    app.quiet = false;
    app.ending = focus_after;
    refill_queue(app);
    save_queue(app);
    settle(hwnd, app);
}

fn stop(hwnd: HWND) {
    let Some(app) = (unsafe { app(hwnd) }) else {
        return;
    };
    match &app.job {
        Some(flag) => {
            flag.store(true, Ordering::Relaxed);
            let said = match app.queue.len() {
                0 => "Stopping.".to_string(),
                n => format!(
                    "Stopping this download. {} in the queue will continue. Press Ctrl+Q to view \
                     the queue.",
                    count(n)
                ),
            };
            say(hwnd, &said);
        }
        None => say(hwnd, "There is no download to stop."),
    }
}

/// News from the job.
fn job_event(hwnd: HWND, app: &mut App, event: Event) {
    match event {
        Event::Step(text) if app.quiet => set_text(hwnd, IDC_STATUS, &text),
        Event::Step(text) => say(hwnd, &text),
        // The queue goes after what is happening, so that comes first in the box.
        Event::Progress(text) => {
            set_text(hwnd, IDC_STATUS, &format!("{text}{}", more_waiting(app)))
        }
        Event::Done {
            mut said,
            path,
            report,
        } => {
            // Enter plays what the list shows, which is not the download
            // while the YouTube window is in front.
            if app.browse.is_some() {
                said = said.replace(
                    " Press Enter to play it.",
                    " You will find it in your downloads, in the main window.",
                );
            }
            app.select = Some(path);
            refresh(hwnd, app);
            say(hwnd, &format!("{said}{}", more_waiting(app)));
            app.reports.extend(report);
            ended(hwnd, app, true);
        }
        Event::Failed(why) => {
            refresh(hwnd, app);
            app.offer_own |= why.contains("may need updating") && ytdlp::uses_installed();
            app.problems.push(why);
            if app.queue.is_empty() && in_front(hwnd) {
                // The problem's own window says it at once.
                set_text(hwnd, IDC_STATUS, "Stopped because of a problem.");
            } else {
                say(
                    hwnd,
                    &format!(
                        "A download failed. VidFetch will give the details once the queue has \
                         finished.{}",
                        more_waiting(app)
                    ),
                );
            }
            ended(hwnd, app, true);
        }
        Event::Said(text) => {
            say(hwnd, &format!("{text}{}", more_waiting(app)));
            ended(hwnd, app, false);
            online::refresh_home(app);
        }
        Event::Refused(refusal) => {
            ended(hwnd, app, false);
            refused(hwnd, app, &refusal);
        }
        Event::Stopped(text) => {
            refresh(hwnd, app);
            say(hwnd, &format!("{text}{}", more_waiting(app)));
            ended(hwnd, app, true);
        }
    }
}

/// The Queue window (Ctrl+Q): what is running, and what waits, which can be
/// taken out. It reads the queue from the main window as it stands, as
/// downloads keep ending and starting while it is open.
fn show_queue(hwnd: HWND) {
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        DialogBoxParamW(
            Some(instance.into()),
            PCWSTR(IDD_QUEUE as usize as *const u16),
            Some(hwnd),
            Some(queue_proc),
            LPARAM(hwnd.0 as isize),
        );
    }
    focus(hwnd, IDC_LIST);
}

/// Shows the queue as it stands in its window, if that is open, keeping the
/// place in the list. Only what differs is touched: a screen reader reads a
/// rebuilt list out again.
fn refill_queue(app: &App) {
    let Some(w) = app.queue_window else { return };
    let now = app.current.as_ref().map_or_else(
        || {
            if app.job.is_some() {
                "Updating yt-dlp.".to_string()
            } else {
                "Nothing.".to_string()
            }
        },
        Queued::label,
    );
    if get_text(w, IDC_Q_NOW) != now {
        set_text(w, IDC_Q_NOW, &now);
    }
    unsafe {
        let Ok(lb) = GetDlgItem(Some(w), IDC_Q_LIST) else {
            return;
        };
        let shown = SendMessageW(lb, LB_GETCOUNT, None, None).0.max(0) as usize;

        let labels: Vec<String> = app.queue.iter().map(Queued::label).collect();
        let at = downloads::chosen(lb).unwrap_or(0);
        if shown == labels.len() {
            // A title come in: that item alone changes.
            let rows = choose::rows(lb);
            for (i, l) in labels.iter().enumerate() {
                if choose::text(lb, i) == *l {
                    continue;
                }
                let t = wide(l);
                SendMessageW(lb, LB_DELETESTRING, Some(WPARAM(i)), None);
                SendMessageW(
                    lb,
                    LB_INSERTSTRING,
                    Some(WPARAM(i)),
                    Some(LPARAM(t.as_ptr() as isize)),
                );
                if rows.contains(&i) {
                    choose::too(lb, i);
                }
            }
            choose::focus_on(lb, at);
            return;
        }
        SendMessageW(lb, LB_RESETCONTENT, None, None);
        for l in &labels {
            let t = wide(l);
            SendMessageW(lb, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
        }
        if !app.queue.is_empty() {
            choose::only(lb, at.min(app.queue.len() - 1));
        }
    }
}

/// Takes what is chosen out of the queue; says what happened, from the window
/// in front.
fn remove_queued(w: HWND, app: &mut App) {
    let chosen = unsafe { GetDlgItem(Some(w), IDC_Q_LIST) }
        .map(choose::rows)
        .unwrap_or_default();
    // From the end, so those before keep their places.
    let removed: Vec<Queued> = chosen
        .into_iter()
        .rev()
        .filter_map(|i| app.queue.remove(i))
        .collect();
    let left = count(app.queue.len());
    let said = match removed.as_slice() {
        [] => "The queue is empty.".to_string(),
        [q] => format!("Removed {}. {left} left in the queue.", q.label()),
        all => format!("Removed {}. {left} left in the queue.", count(all.len())),
    };
    refill_queue(app);
    save_queue(app);
    crate::announce::say(w, &said);
}

unsafe extern "system" fn queue_proc(
    w: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(w, GWLP_USERDATA, lparam.0);
    }
    let main = HWND(GetWindowLongPtrW(w, GWLP_USERDATA) as *mut _);
    let Some(app) = app(main) else { return 0 };
    match message {
        WM_INITDIALOG => {
            app.queue_window = Some(w);
            if let Ok(lb) = GetDlgItem(Some(w), IDC_Q_LIST) {
                choose::watch(lb, 0);
            }
            refill_queue(app);
            let said = match app.queue.len() {
                0 => "The queue is empty.".to_string(),
                n => format!("{} in the queue.", count(n)),
            };
            focus(w, IDC_Q_LIST);
            crate::announce::say(w, &said);
            0
        }
        WM_CONTEXTMENU => {
            let lb = GetDlgItem(Some(w), IDC_Q_LIST).unwrap_or_default();
            if wparam.0 != lb.0 as usize {
                return 0;
            }
            let mouse = at_mouse(lparam);
            if let Some((x, y)) = mouse {
                choose::under(lb, x, y);
            }
            if app.queue.is_empty() {
                crate::announce::say(w, "The queue is empty.");
                return 1;
            }
            let remove = if choose::several(lb) {
                "&Remove selected\tDelete"
            } else {
                "&Remove\tDelete"
            };
            let items = [
                (IDC_Q_REMOVE, remove),
                (IDC_Q_ALL, "&Empty the queue..."),
                CHOOSE_ALL,
            ];
            match downloads::context_menu(w, lb, mouse, &items) {
                Some(IDM_CHOOSE_ALL) => choose::all(lb),
                Some(id) => {
                    let _ = PostMessageW(Some(w), WM_COMMAND, WPARAM(id as usize), LPARAM(0));
                }
                None => {}
            }
            1
        }
        WM_VKEYTOITEM => {
            if (wparam.0 & 0xFFFF) as u16 != VK_DELETE.0 {
                return -1;
            }
            remove_queued(w, app);
            -2
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match (id, code) {
                (IDC_Q_NOW, EN_SETFOCUS) => caret_to_start(w, IDC_Q_NOW),
                (IDC_Q_REMOVE, _) => remove_queued(w, app),
                (IDC_Q_ALL, _) => {
                    let said = empty_queue(main, w);
                    crate::announce::say(w, &said);
                }
                (id, _) if id == IDOK.0 || id == IDCANCEL.0 => {
                    app.queue_window = None;
                    let _ = EndDialog(w, id as isize);
                }
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

/// Asks from `owner`, then empties the queue of the main window `main`; what
/// to say. The one running carries on.
fn empty_queue(main: HWND, owner: HWND) -> String {
    let n = unsafe { app(main) }.map_or(0, |a| a.queue.len());
    if n == 0 {
        return "The queue is already empty.".into();
    }
    if !message::ask(
        owner,
        &format!(
            "Remove all {} from the queue? The current download will continue.",
            count(n)
        ),
        "&Remove all",
        "&Keep",
        false,
    ) {
        return "The queue was not changed.".into();
    }
    // Taken again from the app: downloads moved on behind the question.
    if let Some(app) = unsafe { app(main) } {
        app.queue.clear();
        refill_queue(app);
        save_queue(app);
    }
    "The queue is empty.".into()
}

fn submenu(menu: HMENU, pos: i32) -> HMENU {
    unsafe { GetSubMenu(menu, pos) }
}

/// Whether `id` is one of the Options menu's, which the YouTube window
/// shares (milestone 9 test, 3).
fn is_option(id: i32) -> bool {
    let in_list = |first: i32, len: usize| (first..first + len as i32).contains(&id);
    id == IDM_PLAY_NEXT
        || in_list(IDM_FORMAT, FORMATS.len())
        || in_list(IDM_QUALITY, QUALITIES.len())
        || in_list(IDM_SPEED, SPEEDS.len())
}

/// Whether `id` is one of the File and Help menus', which the YouTube window
/// has too: done from there as from the main window (log entry 20, point 3).
fn is_shared(id: i32) -> bool {
    [
        IDM_ADD,
        IDM_FOLDER,
        IDM_EXPLORER,
        IDM_UPDATE_YTDLP,
        IDM_DENO,
        IDM_IMPORT,
        IDM_BACKUP,
        IDM_EXIT,
        IDM_OPTIONS,
        IDM_NEWER,
        IDM_REPORT,
        IDM_ABOUT,
    ]
    .contains(&id)
        || playing(id).is_some()
}

/// What an item of the Playing menu asks.
fn playing(id: i32) -> Option<listen::Do> {
    usize::try_from(id - IDM_P_WINDOW)
        .ok()
        .and_then(|i| PLAYING.get(i))
        .copied()
}

/// Greys out the Playing menu when nothing plays.
fn fill_playing(menu: HMENU) {
    let state = if listen::is_open() {
        MF_ENABLED
    } else {
        MF_GRAYED
    };
    for i in 0..PLAYING.len() as i32 {
        unsafe {
            let _ = EnableMenuItem(menu, (IDM_P_WINDOW + i) as u32, MF_BYCOMMAND | state);
        }
    }
}

/// The Options menu as `menu`, part of it, opens: `options` is the Options
/// menu of whichever window it is in.
fn fill_options(options: HMENU, cfg: &Config, menu: HMENU) {
    if menu == submenu(options, FORMAT_MENU) {
        let items: Vec<String> = FORMATS.iter().map(|f| f.1.to_string()).collect();
        let at = FORMATS.iter().position(|f| f.0 == cfg.format);
        fill_radio(menu, IDM_FORMAT, &items, at);
    } else if menu == submenu(options, QUALITY_MENU) {
        let items: Vec<String> = QUALITIES.iter().map(|q| q.1.to_string()).collect();
        let at = QUALITIES.iter().position(|q| q.0 == cfg.lines);
        fill_radio(menu, IDM_QUALITY, &items, at);
    } else if menu == submenu(options, SPEED_MENU) {
        let items: Vec<String> = SPEEDS.iter().map(|&x| speed_item(x)).collect();
        let at = SPEEDS.iter().position(|&x| (x - cfg.speed).abs() < 0.01);
        fill_radio(menu, IDM_SPEED, &items, at);
    }
    let tick = |id: i32, on: bool| unsafe {
        CheckMenuItem(
            menu,
            id as u32,
            (MF_BYCOMMAND | if on { MF_CHECKED } else { MF_UNCHECKED }).0,
        );
    };
    tick(IDM_PLAY_NEXT, cfg.play_next);
}

/// A menu is about to open: tick what is chosen, fill the lists of choices,
/// and grey out what cannot apply now, as the user asked (milestone 4 test,
/// section 1). The buttons are never greyed: they say why instead.
fn init_menu(hwnd: HWND, app: &mut App, menu: HMENU) {
    let bar = unsafe { GetMenu(hwnd) };
    fill_options(submenu(bar, OPTIONS_MENU), &app.cfg, menu);
    fill_playing(menu);
    let cfg = &app.cfg;
    let e = downloads::chosen(list(hwnd)).and_then(|i| app.entries.get(i));
    let several = choose::several(list(hwnd));
    let file = e.is_some_and(|e| e.is_file());
    let playlist = e.is_some_and(|e| e.is_playlist());
    let video = file && e.is_some_and(online::knows_video);
    let enable = |id: i32, on: bool| unsafe {
        let _ = EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED },
        );
    };
    enable(IDM_OPEN, e.is_some());
    enable(IDM_EXTERNAL, e.is_some());
    enable(IDM_UPDATE, playlist || app.inside.is_some());
    enable(IDM_DESCRIBE, video);
    enable(IDM_RELATED, video);
    enable(IDM_COMMENTS, video);
    enable(IDM_TRANSCRIPT, video);
    enable(
        IDM_CAPTIONS_TEXT,
        file && e.is_some_and(|e| !library::captions_of(&e.path).is_empty()),
    );
    enable(IDM_CLEAR_QUEUE, !app.queue.is_empty());
    enable(IDM_STOP, app.job.is_some());
    enable(IDM_UPDATE_YTDLP, app.job.is_none());
    let there = e.is_some_and(|e| !e.is_gone());
    for id in [IDM_RENAME, IDM_SHOW] {
        enable(id, there);
    }
    enable(IDM_DELETE, e.is_some());
    enable(IDM_CHOOSE_ALL, e.is_some());
    enable(IDM_MOVE, (there || several) && app.inside.is_none());
    enable(IDM_DENO, app.job.is_none());
    enable(IDM_BACKUP, !app.channels.is_empty());
    enable(IDM_FOLLOW, video);
    enable(IDM_UNFOLLOW, video && !app.channels.is_empty());
    enable(IDM_COPY, video || playlist || several);
    enable(IDM_BROWSER, video || playlist);
    enable(IDM_CHANNELS, !app.channels.is_empty());
    enable(IDM_NEW_VIDEOS, !app.channels.is_empty());
    for id in [IDM_RENAME_CATEGORY, IDM_DELETE_CATEGORY] {
        enable(id, cfg.category.is_some());
    }
}

/// A speed as the Options menu says it: "Normal", "1.25 times as fast".
pub fn speed_item(x: f64) -> String {
    let words = listen::speed_words(x);
    let mut c = words.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Fills `menu` with `items`, numbered from `first`, the chosen one marked
/// with a radio dot.
fn fill_radio(menu: HMENU, first: i32, items: &[String], chosen: Option<usize>) {
    unsafe {
        while GetMenuItemCount(Some(menu)) > 0 {
            if DeleteMenu(menu, 0, MF_BYPOSITION).is_err() {
                break;
            }
        }
        for (i, item) in items.iter().enumerate() {
            let t = wide(item);
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                (first + i as i32) as usize,
                PCWSTR(t.as_ptr()),
            );
        }
        if let Some(at) = chosen {
            let last = first + items.len() as i32 - 1;
            let _ = CheckMenuRadioItem(
                menu,
                first as u32,
                last as u32,
                (first + at as i32) as u32,
                MF_BYCOMMAND.0,
            );
        }
    }
}

/// The shortcuts shown in the menus, in step with vidfetch.rc. Enter,
/// Escape and F1 are the dialog's own.
fn shortcut(key: u16) -> Option<i32> {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    if key == VK_F2.0 && !down(VK_MENU) && !down(VK_CONTROL) && !down(VK_SHIFT) {
        return Some(IDM_RENAME);
    }
    if down(VK_MENU) || !down(VK_CONTROL) {
        return None;
    }
    if down(VK_SHIFT) {
        return match key as u8 {
            b'L' => Some(IDM_CHANNELS),
            b'M' => Some(IDM_MOVE),
            _ => None,
        };
    }
    if key == VK_OEM_COMMA.0 {
        return Some(IDM_OPTIONS);
    }
    match key as u8 {
        b'N' => Some(IDM_ADD),
        b'U' => Some(IDM_UPDATE),
        b'Q' => Some(IDM_QUEUE),
        b'F' => Some(IDM_SEARCH),
        b'L' => Some(IDM_NEW_VIDEOS),
        b'D' => Some(IDM_DOWNLOAD),
        b'O' => Some(IDM_BROWSER),
        b'I' => Some(IDM_DESCRIBE),
        b'H' => Some(IDM_HISTORY),
        b'R' => Some(IDM_RELATED),
        b'K' => Some(IDM_COMMENTS),
        b'T' => Some(IDM_TRANSCRIPT),
        b'Y' => Some(IDM_HOME),
        _ => None,
    }
}

/// Commands from the menus and their shortcuts. Every choice is saved at once
/// and said out loud, as the menu closes without a word.
fn command(hwnd: HWND, app: &mut App, id: i32) -> bool {
    let in_list = |first: i32, len: usize| (first..first + len as i32).contains(&id);
    if on_several(hwnd, app, id) {
        return true;
    }
    if online::download_command(hwnd, app, id) {
        return true;
    }
    if gone_command(hwnd, app, id) {
        return true;
    }
    if let Some(what) = playing(id) {
        if !listen::ask(what) {
            listen::nothing(hwnd);
        }
        return true;
    }
    let said = match id {
        IDM_HOME => {
            online::home(hwnd, app);
            return true;
        }
        IDM_IMPORT => {
            import_channels(hwnd, app);
            return true;
        }
        IDM_BACKUP => {
            backup_channels(hwnd, app);
            return true;
        }
        IDM_DENO => {
            fetch_deno(hwnd, app);
            return true;
        }
        IDM_NEWER => {
            say(hwnd, "Checking for a newer version.");
            look_for_newer(app.main.unwrap_or(hwnd), true);
            return true;
        }
        IDM_MOVE => {
            category::move_chosen(hwnd, app);
            return true;
        }
        IDM_CAPTIONS_TEXT => {
            if let Some(e) = chosen(hwnd, app) {
                read_captions(hwnd, &e);
            }
            return true;
        }
        IDM_NEW_CATEGORY => {
            if let Some(name) = category::new_category(hwnd, app) {
                say(
                    hwnd,
                    &format!(
                        "Created the category {name}. To view it or download to it, select it in \
                         the Category box, Alt+C. To move a download into it, press Ctrl+Shift+M \
                         on the download."
                    ),
                );
            }
            focus(hwnd, IDC_LIST);
            return true;
        }
        IDM_RENAME_CATEGORY => {
            category::rename(hwnd, app);
            return true;
        }
        IDM_DELETE_CATEGORY => {
            category::delete(hwnd, app);
            return true;
        }
        IDM_PLAY_NEXT => {
            app.cfg.play_next = !app.cfg.play_next;
            listen::play_next(app.cfg.play_next);
            if app.cfg.play_next {
                "Continuous play is on. The next item in the list will play automatically."
                    .to_string()
            } else {
                "Continuous play is off. Playback will stop at the end of each item.".to_string()
            }
        }
        id if in_list(IDM_SPEED, SPEEDS.len()) => {
            app.cfg.speed = SPEEDS[(id - IDM_SPEED) as usize];
            listen::options(app.cfg.speed, app.cfg.cut_silence);
            format!(
                "Playing speed: {}. To change it while playing, press Shift with the Up or Down \
                 arrow.",
                listen::speed_words(app.cfg.speed)
            )
        }
        IDM_ADD => {
            add(hwnd, app, "");
            return true;
        }
        IDM_FOLDER => {
            choose_folder(hwnd, app);
            return true;
        }
        IDM_EXPLORER => {
            let folder = app.cfg.output_folder();
            let _ = std::fs::create_dir_all(&folder);
            downloads::open_folder(&folder);
            return true;
        }
        IDM_UPDATE_YTDLP => {
            if app.job.is_some() {
                say(
                    hwnd,
                    "A download is in progress. Please try again once it has finished.",
                );
            } else {
                app.job = Some(job::update_ytdlp(app.main.unwrap_or(hwnd)));
                app.quiet = false;
            }
            return true;
        }
        IDM_EXIT => {
            unsafe {
                let _ = PostMessageW(
                    Some(app.main.unwrap_or(hwnd)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            return true;
        }
        IDM_STOP => {
            stop(hwnd);
            return true;
        }
        IDM_QUEUE => {
            show_queue(hwnd);
            return true;
        }
        IDM_CLEAR_QUEUE => {
            let said = empty_queue(hwnd, hwnd);
            say(hwnd, &said);
            return true;
        }
        IDM_OPEN => {
            if let Some(e) = chosen(hwnd, app) {
                if e.is_playlist() {
                    open_playlist(hwnd, app, &e);
                } else if let Some(at) = downloads::chosen(list(hwnd)) {
                    play(hwnd, app, at);
                }
            }
            return true;
        }
        IDM_EXTERNAL => {
            if let Some(e) = chosen(hwnd, app) {
                let said = downloads::open(hwnd, &e);
                say(hwnd, &said);
            }
            return true;
        }
        IDM_BACK => {
            // From all the downloads, back is YouTube home (log entry 9, Q2).
            if !back(hwnd, app) {
                online::home(hwnd, app);
            }
            return true;
        }
        IDM_UPDATE => {
            // Among a playlist's videos, the playlist itself.
            let here = app.inside.clone().map(|folder| library::Entry {
                category: String::new(),
                name: folder
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                kind: Kind::Playlist {
                    videos: 0,
                    url: library::read_record(&folder)
                        .map(|r| r.url)
                        .unwrap_or_default(),
                },
                made: std::time::SystemTime::now(),
                path: folder,
            });
            if let Some(e) = here.or_else(|| chosen(hwnd, app)) {
                match &e.kind {
                    Kind::Playlist { url, .. } if !url.is_empty() => {
                        let folder = e.path.parent().map(PathBuf::from).unwrap_or_default();
                        let into = Some(e.path.clone());
                        submit(hwnd, app, url.clone(), true, into, folder, None);
                    }
                    Kind::Playlist { .. } => say(
                        hwnd,
                        &format!(
                            "The web address of the playlist {} is not known. Please download it \
                             again with Ctrl+N.",
                            e.name
                        ),
                    ),
                    _ => say(
                        hwnd,
                        &format!(
                            "{} is not a playlist. Please select the playlist you want to update.",
                            e.name
                        ),
                    ),
                }
            }
            return true;
        }
        IDM_RENAME => {
            if let Some(e) = chosen(hwnd, app).filter(|e| !busy_with(hwnd, app, e)) {
                if let Some((path, said)) = downloads::rename(hwnd, &e) {
                    if let Some(record) = Config::past_path() {
                        library::moved_folder(&record, &e.path, &path);
                    }
                    crate::places::moved(&e.path, &path);
                    app.select = Some(path);
                    refresh(hwnd, app);
                    say(hwnd, &said);
                }
                focus(hwnd, IDC_LIST);
            }
            return true;
        }
        IDM_SHOW => {
            if let Some(e) = chosen(hwnd, app) {
                downloads::show_in_explorer(&e.path);
            }
            return true;
        }
        IDM_DELETE => {
            if let Some(e) = chosen(hwnd, app) {
                delete(hwnd, app, vec![e]);
            }
            return true;
        }
        IDM_HELP => {
            help(hwnd);
            return true;
        }
        IDM_CHOOSE_ALL => {
            focus(hwnd, IDC_LIST);
            choose::all(list(hwnd));
            return true;
        }
        IDM_OPTIONS => {
            options(hwnd, app);
            return true;
        }
        IDM_REPORT => {
            crate::report::report(hwnd);
            return true;
        }
        IDM_ABOUT => {
            message::about(hwnd, &about());
            return true;
        }
        id if in_list(IDM_FORMAT, FORMATS.len()) => {
            app.cfg.format = FORMATS[(id - IDM_FORMAT) as usize].0;
            format!(
                "Downloads will now be saved as: {}.",
                app.cfg.format_label()
            )
        }
        id if in_list(IDM_QUALITY, QUALITIES.len()) => {
            app.cfg.lines = QUALITIES[(id - IDM_QUALITY) as usize].0;
            format!(
                "Picture quality: {}. This does not affect sound only downloads.",
                app.cfg.quality_label()
            )
        }
        _ => return false,
    };
    app.cfg.save();
    say(hwnd, &said);
    true
}

fn choose_folder(hwnd: HWND, app: &mut App) {
    let current = app.cfg.output_folder();
    if let Some(folder) = pick_folder(hwnd, Some(&current), "Select the folder for downloads") {
        let said = use_folder(hwnd, app, folder);
        say(hwnd, &said);
    }
    focus(hwnd, IDC_LIST);
}

/// Downloads go into `folder` from now on, and the list shows what is there,
/// once the user has agreed to anything loose in it being moved; what to say.
fn use_folder(hwnd: HWND, app: &mut App, folder: PathBuf) -> String {
    let loose = library::list(&folder).len();
    if loose > 0
        && !message::ask(
            hwnd,
            &format!(
                "{} already contains {}, such as sound files, video files or playlists. VidFetch \
                 organises downloads in category folders, so it would move them to a subfolder \
                 named Uncategorised. Move them, or keep your current output folder?",
                folder.display(),
                count(loose)
            ),
            "&Move them",
            "&Keep current folder",
            false,
        )
    {
        return "The output folder was not changed.".into();
    }
    app.cfg.output_folder = Some(folder.clone());
    app.cfg.category = None;
    app.cfg.save();
    let moved = category::tidy(app);
    let main = app.main.unwrap_or(hwnd);
    category::fill(main, app);
    app.inside = None;
    name_list(main, app);
    refresh(main, app);
    let moved = if moved > 0 {
        format!(" {} moved to Uncategorised.", count(moved))
    } else {
        String::new()
    };
    format!(
        "Downloads will now be saved in {}. The list shows the {} in that folder.{moved}",
        folder.display(),
        count(app.entries.len())
    )
}

/// A folder picker. None when cancelled, which is not a problem to report.
pub fn pick_folder(owner: HWND, start: Option<&Path>, title: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let title = wide(title);
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        if let Some(start) = start.filter(|p| p.is_dir()) {
            let path = wide(&start.display().to_string());
            if let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(path.as_ptr()), None)
            {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        path.map(PathBuf::from)
    }
}

fn about() -> String {
    format!(
        "VidFetch, version {}.\n\nAn accessible interface for YouTube, designed for screen reader \
         users, which can also download from many other video sites. Free and open source, under \
         the MIT licence.\n\nDeveloped by Laurent Cadet de Fontenay, with assistance from Claude. \
         Downloading is powered by yt-dlp (Unlicense), obtained from its official GitHub page. \
         Picture and sound are combined by Windows Media Foundation.\n\n{}\n\nFor more details, \
         press F1 for the guide.",
        env!("CARGO_PKG_VERSION"),
        ytdlp::in_use()
    )
}

/// Say it in the Status box and out loud, for things that happen without
/// focus moving: a choice from a menu, a download starting or ending.
pub fn say(hwnd: HWND, text: &str) {
    set_text(hwnd, IDC_STATUS, text);
    if !HUSH.with(|h| h.get()) {
        // What the main window says while the YouTube window is in front, such
        // as yt-dlp being fetched, can be read again there too.
        if let Some((_, b)) = OVER_MAIN.with(|o| o.get()).filter(|o| o.0 == hwnd) {
            set_text(b, IDC_STATUS, text);
        }
        crate::announce::say(hwnd, text);
    }
}

const HELP: &str = include_str!("help.html");

/// F1, or Help in the Help menu: the help page in the default browser, where
/// a screen reader can move from heading to heading.
fn help(hwnd: HWND) {
    let written = Config::dir().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join("help.html");
        std::fs::write(
            &path,
            HELP.replace("{{VERSION}}", env!("CARGO_PKG_VERSION")),
        )
        .ok()?;
        Some(path)
    });
    let Some(path) = written else {
        message::problem(
            hwnd,
            "The guide could not be opened, because it could not be saved to the settings folder.",
        );
        return;
    };
    // A file:/// address goes to the default browser; a bare path can bring
    // up an "Open with" chooser instead, which ShellExecute calls success.
    let url = file_url(&path);
    let r = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            Some(hwnd),
            &windows::core::HSTRING::from("open"),
            &windows::core::HSTRING::from(url.as_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize <= 32 {
        message::problem(
            hwnd,
            &format!(
                "The guide could not be opened in your browser. You can open it from File \
                 Explorer, at {}.",
                path.display()
            ),
        );
    }
}

/// `C:\Users\Ann Lee\help.html` as `file:///C:/Users/Ann%20Lee/help.html`.
fn file_url(path: &Path) -> String {
    let mut url = String::from("file:///");
    for b in path.to_string_lossy().replace('\\', "/").bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'.' | b'-' | b'_' | b'~' => {
                url.push(b as char)
            }
            _ => url += &format!("%{b:02X}"),
        }
    }
    url
}

// ---------------------------------------------------------------- control helpers

pub fn set_text(hwnd: HWND, id: i32, text: &str) {
    let t = wide(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    unsafe {
        let _ = SetDlgItemTextW(hwnd, id, PCWSTR(t.as_ptr()));
    }
    // Leave the caret where it is in the box being typed in.
    let typing = unsafe { GetDlgItem(Some(hwnd), id).is_ok_and(|c| GetFocus() == c) };
    if !typing {
        caret_to_start(hwnd, id);
    }
}

pub fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        let Ok(control) = GetDlgItem(Some(hwnd), id) else {
            return String::new();
        };
        let len = GetWindowTextLengthW(control).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(control, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n]).replace("\r\n", "\n")
    }
}

/// Put the caret at the start, so review with the arrow keys begins at the top.
pub fn caret_to_start(hwnd: HWND, id: i32) {
    unsafe {
        if let Ok(edit) = GetDlgItem(Some(hwnd), id) {
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            SendMessageW(edit, EM_SCROLLCARET, None, None);
        }
    }
}

/// Move focus the way a dialog expects (WM_NEXTDLGCTL), so the dialog manager
/// also moves the default-button highlight. A bare SetFocus leaves it behind.
pub fn focus(hwnd: HWND, id: i32) {
    unsafe {
        if let Ok(control) = GetDlgItem(Some(hwnd), id) {
            SendMessageW(
                hwnd,
                WM_NEXTDLGCTL,
                Some(WPARAM(control.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn unique_letters(items: &[(i32, &str)]) {
        let mut letters: Vec<char> = items
            .iter()
            .filter(|i| i.0 != 0)
            .map(|i| i.1.split_once('&').unwrap().1.chars().next().unwrap())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        letters.sort_unstable();
        let n = letters.len();
        letters.dedup();
        assert_eq!(letters.len(), n, "{items:?}");
    }

    /// Menu titles and control labels both answer Alt+letter in the main
    /// window, so no letter may be used twice.
    #[test]
    fn main_window_alt_letters_are_unique() {
        let rc = include_str!("../vidfetch.rc");
        let block = |start: &str| {
            let b = &rc[rc.find(start).unwrap()..];
            b[..b.find("\nEND").unwrap()].to_string()
        };
        let (main, bar) = (block("IDD_MAIN DIALOGEX"), block("IDR_MENU MENU"));
        let letter = |line: &str| {
            let q = line.split('"').nth(1)?;
            let at = q.find('&')?;
            q[at + 1..].chars().next().map(|c| c.to_ascii_lowercase())
        };
        let mut letters: Vec<char> = main
            .lines()
            .filter(|l| {
                let l = l.trim_start();
                l.starts_with("LTEXT")
                    || l.starts_with("DEFPUSHBUTTON")
                    || l.starts_with("PUSHBUTTON")
            })
            // The Enter button's other words keep its letter, P.
            .chain([
                "\"Show the &playlist's videos\"",
                "\"O&pen the channel's videos\"",
            ])
            .filter_map(letter)
            .collect();
        // Top-level menus only: indented by exactly four spaces.
        letters.extend(
            bar.lines()
                .filter(|l| l.starts_with("    POPUP"))
                .filter_map(letter),
        );
        assert_eq!(letters.len(), 19, "{letters:?}");
        let mut sorted = letters.clone();
        sorted.sort();
        sorted.dedup();
        // The Enter button counted three times, as its words change.
        assert_eq!(sorted.len(), letters.len() - 2, "{letters:?}");
    }

    /// The same in the YouTube window, and in the Play window.
    #[test]
    fn other_windows_alt_letters_are_unique() {
        let rc = include_str!("../vidfetch.rc");
        for (dialog, bar) in [
            ("IDD_BROWSE DIALOGEX", Some("IDR_BROWSE MENU")),
            ("IDD_PLAY DIALOGEX", None),
            ("IDD_ASK_THREE DIALOGEX", None),
            ("IDD_REPORT DIALOGEX", None),
            ("IDD_OPTIONS DIALOGEX", None),
        ] {
            let mut letters: Vec<char> = Vec::new();
            for start in std::iter::once(dialog).chain(bar) {
                let b = &rc[rc.find(start).unwrap()..];
                let b = &b[..b.find("\nEND").unwrap()];
                for line in b.lines().filter(|l| {
                    l.starts_with("    POPUP")
                        || l.contains("LTEXT")
                        || l.contains("PUSHBUTTON")
                        || l.contains("CHECKBOX")
                }) {
                    let q = line.split('"').nth(1).unwrap();
                    if let Some(at) = q.find('&') {
                        letters.push(q[at + 1..].chars().next().unwrap().to_ascii_lowercase());
                    }
                }
            }
            let n = letters.len();
            letters.sort_unstable();
            letters.dedup();
            assert_eq!(letters.len(), n, "{dialog}: {letters:?}");
        }
    }

    /// Within each menu, every item's letter is unique.
    #[test]
    fn menu_letters_are_unique_within_each_menu() {
        let rc = include_str!("../vidfetch.rc");
        let bar = |start: &str| {
            let bar = &rc[rc.find(start).unwrap()..];
            bar[..bar.find("\nEND").unwrap()].to_string()
        };
        let bars = bar("IDR_MENU MENU") + &bar("IDR_BROWSE MENU");
        let mut menu: Vec<char> = Vec::new();
        for line in bars.lines() {
            if line.starts_with("    POPUP") {
                menu.clear();
            } else if line.starts_with("        MENUITEM \"") || line.starts_with("        POPUP") {
                let q = line.split('"').nth(1).unwrap();
                if let Some(at) = q.find('&') {
                    let c = q[at + 1..].chars().next().unwrap().to_ascii_lowercase();
                    assert!(!menu.contains(&c), "{c} twice: {line}");
                    menu.push(c);
                }
            }
        }
    }

    /// The same in the context menus, whatever is chosen.
    #[test]
    fn context_menu_letters_are_unique() {
        let entry = |kind| library::Entry {
            category: String::new(),
            name: String::new(),
            kind,
            made: std::time::SystemTime::now(),
            path: PathBuf::new(),
        };
        let mut menus = Vec::new();
        for inside in [false, true] {
            menus.extend([empty_menu(inside), several_menu(inside)]);
            menus.push(menu_for(&entry(Kind::Sound), inside, true, true, true));
        }
        let list = Kind::Playlist {
            videos: 1,
            url: String::new(),
        };
        menus.push(menu_for(&entry(list), false, false, false, true));
        for m in menus {
            unique_letters(&m);
        }
    }

    /// The menu positions in ui.rs match the template.
    #[test]
    fn menu_positions_match_the_template() {
        let rc = include_str!("../vidfetch.rc");
        let bar = &rc[rc.find("IDR_MENU MENU").unwrap()..];
        let tops: Vec<&str> = bar.lines().filter(|l| l.starts_with("    POPUP")).collect();
        assert!(tops[OPTIONS_MENU as usize].contains("&Options"));
        let options = &bar[bar.find("\"&Options\"").unwrap()..];
        let options = &options[..options.find("\n    END").unwrap()];
        let items: Vec<&str> = options
            .lines()
            .filter(|l| l.starts_with("        MENUITEM") || l.starts_with("        POPUP"))
            .collect();
        assert!(items[FORMAT_MENU as usize].contains("&Download as"));
        assert!(items[QUALITY_MENU as usize].contains("Picture &quality"));
        assert!(items[SPEED_MENU as usize].contains("Playing &speed"));
        let bar = &rc[rc.find("IDR_BROWSE MENU").unwrap()..];
        let tops: Vec<&str> = bar.lines().filter(|l| l.starts_with("    POPUP")).collect();
        assert!(tops[online::OPTIONS_MENU as usize].contains("&Options"));
        // The Playing menu's numbers, in the order of what they ask.
        for (i, name) in [
            "WINDOW", "PAUSE", "STOP", "WHAT", "NEXT", "PREVIOUS", "QUIETER", "LOUDER",
        ]
        .iter()
        .enumerate()
        {
            let line = rc
                .lines()
                .find(|l| l.starts_with(&format!("#define IDM_P_{name} ")))
                .unwrap();
            assert!(line.ends_with(&(IDM_P_WINDOW + i as i32).to_string()));
        }
    }

    #[test]
    fn help_addresses_are_percent_encoded() {
        assert_eq!(
            file_url(Path::new(r"C:\Users\Ann Lee\VidFetch\help.html")),
            "file:///C:/Users/Ann%20Lee/VidFetch/help.html"
        );
    }

    #[test]
    fn deleting_leaves_the_focus_where_the_first_was() {
        let e = |n: &str| library::Entry {
            path: PathBuf::from(n),
            category: String::new(),
            name: n.into(),
            kind: library::Kind::Sound,
            made: std::time::SystemTime::UNIX_EPOCH,
        };
        let all = ["a", "b", "c", "d"].map(e);
        let to = |gone: &[&str]| {
            let gone: Vec<PathBuf> = gone.iter().map(PathBuf::from).collect();
            neighbour(&all, &gone.iter().collect::<Vec<_>>()).map(|e| e.path.clone())
        };
        let at = |n: &str| Some(PathBuf::from(n));
        assert_eq!(to(&["a", "b"]), at("c"));
        assert_eq!(to(&["b"]), at("c"));
        assert_eq!(to(&["a", "c"]), at("b"));
        assert_eq!(to(&["c", "d"]), at("b"));
        assert_eq!(to(&["a", "b", "c", "d"]), None);
    }
}
