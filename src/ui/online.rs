//! The YouTube window: search results, what is new from the channels
//! followed, those channels, a channel's videos and playlists, a playlist's
//! videos, and what was played lately (log entry 3, plans 1 and 2; idea 9).
//! One list, one set of keys, whatever it shows: Enter plays, Ctrl+D
//! downloads, the context menu has the rest, Backspace goes back one list
//! at a time, as in File Explorer, closing the window from the first, and
//! Escape closes the window from any list (log entry 6, Q1).
//!
//! These lists were in the main window at first, under its Category box,
//! which then made no sense and cleared them when changed; the user asked
//! for "its own window to avoid confusion" (milestone 4 test, sections 3 and
//! 5). The window stands in front of the main one, which waits, as a dialog
//! box's owner does, but downloads carry on behind it.
//!
//! Everything online is looked up on a thread of its own, so the window
//! stays free; one lookup at a time, and Escape stops it.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::channels::{self, Channel};
use crate::history::{self, Played};
use crate::places;
use crate::youtube::{self, Playlist, Query, SearchFor, Video};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

/// A lookup has finished: its LPARAM is a boxed `(number, Found)`.
pub const WM_FOUND: u32 = WM_APP + 22;

const IDD_BROWSE: u16 = 111;
const IDC_B_DOWNLOAD: i32 = 1120;
const IDC_B_SEARCH: i32 = 1121;
const IDC_B_CLOSE: i32 = 1122;
pub const IDM_PLAYLISTS: i32 = 2053;
pub const IDM_CLOSE: i32 = 2054;

/// Where the Options menu sits in this window, in step with vidfetch.rc.
pub const OPTIONS_MENU: i32 = 4;

/// How many channels are looked at at once.
const AT_ONCE: usize = 8;
/// How long a sound's address, from yt-dlp, is trusted: YouTube's last six
/// hours.
const FRESH: Duration = Duration::from_secs(3 * 3600);

/// The sounds' addresses found, by video: while one plays, the next one's is
/// found, so Page Down plays it at once.
pub type Sounds = Arc<Mutex<HashMap<String, Sound>>>;

pub enum Sound {
    Finding,
    Found(String, Instant),
}

#[derive(Clone)]
pub enum Row {
    /// A video, and whether it is new since the user last looked.
    Video {
        v: Video,
        new: bool,
    },
    Channel(Channel),
    /// The last line of a channel's videos: its playlists.
    Playlists(Channel),
    Playlist(Playlist),
    /// The key to YouTube's next page.
    More(String),
    /// Something played lately.
    Played(Played),
    /// A line of YouTube home: where it goes, and the line as shown.
    Home(Place, String),
}

/// Where a line of YouTube home goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Search,
    New,
    Channels,
    History,
    Address,
    Downloads,
    /// yt-dlp is not here yet: gets it.
    SetUp,
}

/// YouTube home: everything VidFetch does, one line each, so a newcomer finds
/// it all with the arrow keys (log entry 9, Q2).
fn home_rows(app: &App) -> Vec<Row> {
    let channels = app.channels.len();
    let played = history::load().len();
    let downloads = library::list_all(&app.cfg.output_folder(), None).len();
    let mut rows = vec![
        Row::Home(Place::Search, "Search YouTube".into()),
        Row::Home(
            Place::New,
            if channels == 0 {
                "New videos from your channels: you follow none yet".into()
            } else {
                "New videos from your channels".into()
            },
        ),
        Row::Home(
            Place::Channels,
            if channels == 0 {
                "Your channels: none yet".into()
            } else {
                format!("Your channels: {channels}")
            },
        ),
        Row::Home(
            Place::History,
            if played == 0 {
                "Recently played: nothing yet".into()
            } else {
                format!("Recently played: {played}")
            },
        ),
        Row::Home(Place::Address, "Play or download from a web address".into()),
        Row::Home(
            Place::Downloads,
            if downloads == 0 {
                "Your downloads, in the main window: none yet".into()
            } else {
                format!("Your downloads, in the main window: {downloads}")
            },
        ),
    ];
    // Only if it could not be fetched as VidFetch started.
    if ytdlp::find().is_none() && app.job.is_none() {
        rows.push(Row::Home(
            Place::SetUp,
            "Set up downloading: yt-dlp is not installed yet".into(),
        ));
    }
    rows
}

/// YouTube home counts again, if it is shown and something it says has
/// changed; the line chosen stays chosen.
pub fn refresh_home(app: &mut App) {
    let Some(b) = app.browse else { return };
    let rows = home_rows(app);
    let at = downloads::chosen(list(b)).unwrap_or(0);
    let Some(o) = app
        .online
        .last_mut()
        .filter(|o| matches!(o.shows, Shows::Home))
    else {
        return;
    };
    let line = |r: &Row| r.line(false);
    if o.rows.iter().map(line).eq(rows.iter().map(line)) {
        return;
    }
    o.at = at.min(rows.len() - 1);
    o.rows = rows;
    show_top(b, app);
}

impl Row {
    /// The line in the list; `channel`: say each video's channel, which a
    /// channel's own list does not need.
    fn line(&self, channel: bool) -> String {
        match self {
            Row::Video { v, new } => {
                let line = if channel {
                    v.line()
                } else {
                    Video {
                        channel: String::new(),
                        ..v.clone()
                    }
                    .line()
                };
                if *new {
                    format!("New: {line}")
                } else {
                    line
                }
            }
            Row::Channel(c) => format!("{}: YouTube channel", c.name),
            Row::Playlists(c) => format!("Playlists by {}: press Enter to list them", c.name),
            Row::Playlist(p) if p.count.is_empty() => format!("{}: playlist", p.title),
            Row::Playlist(p) => format!("{}: playlist, {}", p.title, p.count),
            Row::Played(p) => {
                let what = if p.video().is_some() {
                    "on YouTube"
                } else if std::path::Path::new(&p.key).exists() {
                    "downloaded"
                } else {
                    "download no longer available"
                };
                let place = match places::get(&p.key) {
                    Some(at) => format!(", stopped at {}", listen::clock(at)),
                    None => String::new(),
                };
                format!(
                    "{}: {what}{place}, played {}",
                    p.name,
                    youtube::ago(youtube::now(), p.when)
                )
            }
            Row::More(_) => "More: press Enter to load the next page".into(),
            Row::Home(_, line) => line.clone(),
        }
    }

    fn playable(&self) -> bool {
        match self {
            Row::Video { v, .. } => !is_live(v),
            Row::Played(_) => true,
            _ => false,
        }
    }

    /// The YouTube video it is, or that a download played came from.
    fn about(&self) -> Option<Video> {
        self.video().or_else(|| match self {
            Row::Played(p) => {
                let id = youtube_id(&page_of(p)?)?;
                Some(Video {
                    id,
                    title: p.name.clone(),
                    ..Video::default()
                })
            }
            _ => None,
        })
    }

    /// The YouTube video it plays, if it is one: not for a download.
    fn video(&self) -> Option<Video> {
        match self {
            Row::Video { v, .. } => Some(v.clone()),
            Row::Played(p) => p.video().map(|id| Video {
                id: id.to_string(),
                title: p.name.clone(),
                ..Video::default()
            }),
            _ => None,
        }
    }
}

/// The web address a download played came from, if VidFetch knows it.
fn page_of(p: &Played) -> Option<String> {
    let known = Some(p.page.clone()).filter(|page| !page.is_empty());
    known.or_else(|| library::source_of(&Config::past_path()?, std::path::Path::new(&p.key)))
}

/// Has Recently played note where its downloads came from: before some are
/// deleted, and forgotten.
pub fn learn_sources() {
    if let Some(record) = Config::past_path() {
        history::learn(|file| library::source_of(&record, file));
    }
}

/// A live stream, which VidFetch cannot take: it takes sound and picture over
/// plain web requests, and a live stream only comes in pieces.
fn is_live(v: &Video) -> bool {
    v.length == "live now"
}

const LIVE: &str =
    "VidFetch cannot play or download a live stream. Once the stream has ended, YouTube usually \
     makes it available as an ordinary video.";

#[derive(Clone)]
pub enum Shows {
    Search(Query),
    /// The videos beside a video: its id and title.
    Related(String, String),
    /// A channel's own search.
    ChannelSearch(Channel, String),
    New,
    Channels,
    Channel(Channel),
    Playlists(Channel),
    Playlist(Playlist),
    History,
    Home,
}

/// One list, and which row was chosen when it was left.
pub struct Online {
    pub shows: Shows,
    pub rows: Vec<Row>,
    pub at: usize,
    /// Shown while what it lists is being looked up.
    pub loading: bool,
}

pub enum Found {
    Search {
        query: Query,
        more: bool,
        result: Result<youtube::Results, String>,
        slow: bool,
    },
    New {
        videos: Vec<(Video, bool)>,
        /// Each channel reached, with its name and the videos it listed.
        listed: Vec<(String, String, Vec<String>)>,
        failed: Vec<String>,
    },
    Channel {
        channel: Channel,
        more: bool,
        result: Result<youtube::Results, String>,
    },
    Related {
        id: String,
        title: String,
        more: bool,
        result: Result<youtube::Results, String>,
    },
    ChannelSearch {
        channel: Channel,
        query: String,
        more: bool,
        result: Result<youtube::Results, String>,
    },
    Comments {
        name: String,
        result: Result<String, String>,
    },
    Transcript {
        name: String,
        result: Result<String, String>,
    },
    Playlists {
        channel: Channel,
        result: Result<Vec<Playlist>, String>,
    },
    Playlist {
        playlist: Playlist,
        more: bool,
        result: Result<youtube::Results, String>,
    },
    /// A channel to show: its id and name.
    OpenChannel(Result<(String, String), String>),
    Follow(Result<(String, String), String>),
    Unfollow(Result<(String, String), String>),
    Listen {
        url: String,
        name: String,
    },
    Describe {
        name: String,
        result: Result<String, String>,
    },
}

/// A name in a label, where an & would make a mnemonic.
fn plain(name: &str) -> String {
    name.replace('&', "&&")
}

/// The list's label for what it shows: always with W as its letter.
fn label(o: &Online) -> String {
    match &o.shows {
        Shows::Search(q) => format!("Results sho&wn for {}:", plain(&q.text)),
        Shows::Related(_, t) => format!("Videos related to {}, as sho&wn on YouTube:", plain(t)),
        Shows::ChannelSearch(c, q) => {
            format!("Results sho&wn from {} for {}:", plain(&c.name), plain(q))
        }
        Shows::New => "Ne&w videos from your channels, newest first:".into(),
        Shows::Channels => "Channels you follo&w:".into(),
        Shows::Channel(c) => format!("Latest videos by {}, ne&west first:", plain(&c.name)),
        Shows::Playlists(c) => format!("Playlists sho&wn on the channel {}:", plain(&c.name)),
        Shows::Playlist(p) if p.title.is_empty() => {
            "Videos in the playlist, sho&wn in its order:".into()
        }
        Shows::Playlist(p) => format!(
            "Videos in the playlist {}, sho&wn in its order:",
            plain(&p.title)
        ),
        Shows::History => "Recently played, ne&west first:".into(),
        Shows::Home => "YouTube Home Menu:".into(),
    }
}

/// The window's title for what it shows.
fn title(o: &Online) -> String {
    let what = match &o.shows {
        Shows::Search(q) => format!("YouTube results for {}", q.text),
        Shows::Related(_, t) => format!("Related to {t}"),
        Shows::ChannelSearch(c, q) => format!("{} results for {q}", c.name),
        Shows::New => "New videos from your channels".into(),
        Shows::Channels => "Your channels".into(),
        Shows::Channel(c) => c.name.clone(),
        Shows::Playlists(c) => format!("Playlists by {}", c.name),
        Shows::Playlist(p) if p.title.is_empty() => "Playlist".into(),
        Shows::Playlist(p) => p.title.clone(),
        Shows::History => "Recently played".into(),
        Shows::Home => "YouTube home".into(),
    };
    format!("{what} - VidFetch")
}

/// The Enter button's words for the row chosen.
fn enter_words(row: Option<&Row>) -> &'static str {
    match row {
        Some(Row::Channel(_)) => "O&pen channel  Enter",
        Some(Row::Playlists(_)) => "O&pen playlists  Enter",
        Some(Row::Playlist(_)) => "O&pen playlist  Enter",
        Some(Row::More(_)) => "Load &more  Enter",
        Some(Row::Home(..)) => "O&pen  Enter",
        _ => "&Play  Enter",
    }
}

fn top_row(app: &App, at: Option<usize>) -> Option<&Row> {
    app.online.last().and_then(|o| o.rows.get(at?))
}

fn chosen_row(hwnd: HWND, app: &App) -> Option<(usize, Row)> {
    let at = downloads::chosen(list(hwnd))?;
    Some((at, top_row(app, Some(at))?.clone()))
}

/// Every row chosen, in order.
fn chosen_rows(hwnd: HWND, app: &App) -> Vec<Row> {
    choose::rows(list(hwnd))
        .into_iter()
        .filter_map(|i| top_row(app, Some(i)).cloned())
        .collect()
}

fn count_of(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The main window, from it or from the YouTube window.
fn main_of(hwnd: HWND, app: &App) -> HWND {
    app.main.unwrap_or(hwnd)
}

// ---------------------------------------------------------------- the window

/// Opens the YouTube window in front of the main one, with `first` done in
/// it, and runs it until it closes. Already open, `first` is done in it.
fn open<F: FnOnce(HWND, &mut App)>(hwnd: HWND, app: &mut App, first: F) {
    if let Some(b) = app.browse {
        first(b, app);
        return;
    }
    let main = main_of(hwnd, app);
    let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let b = match unsafe {
        CreateDialogParamW(
            Some(instance.into()),
            PCWSTR(IDD_BROWSE as usize as *const u16),
            Some(main),
            Some(proc),
            LPARAM(app as *mut App as isize),
        )
    } {
        Ok(b) => b,
        Err(e) => {
            say(main, &format!("The YouTube window could not open: {e}"));
            return;
        }
    };
    app.browse = Some(b);
    super::OVER_MAIN.with(|o| o.set(Some((main, b))));
    // Home is always at the bottom, so Backspace comes back to it.
    app.online.push(Online {
        shows: Shows::Home,
        rows: home_rows(app),
        at: 0,
        loading: false,
    });
    show_top(b, app);
    unsafe {
        let _ = EnableWindow(main, false);
        let _ = ShowWindow(b, SW_SHOW);
        let _ = SetForegroundWindow(b);
    }
    first(b, app);
    // From here, the window's own handler has the app: this one is left be.
    run(b);
    focus(main, IDC_LIST);
    // What waited for the main window to be in front.
    if let Some(app) = unsafe { super::app(main) } {
        settle(main, app);
    }
}

/// The window's own message loop, as the main window's: its shortcuts, then
/// the dialog's keys.
fn run(b: HWND) {
    let mut msg = MSG::default();
    while unsafe { IsWindow(Some(b)) }.as_bool() {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            // VidFetch is ending: the main loop takes the quit.
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            return;
        }
        if listen::dialog_message(&msg) {
            continue;
        }
        let ours = msg.hwnd == b || unsafe { IsChild(b, msg.hwnd) }.as_bool();
        // Alt+W is the list's letter in every list, and YouTube Home Menu's
        // name has no W to carry it.
        if ours && msg.message == WM_SYSKEYDOWN && msg.wParam.0 == b'W' as usize {
            focus(b, IDC_LIST);
            continue;
        }
        if ours && msg.message == WM_KEYDOWN {
            if let Some(id) = shortcut(msg.wParam.0 as u16) {
                unsafe {
                    SendMessageW(b, WM_COMMAND, Some(WPARAM(id as usize)), None);
                }
                continue;
            }
        }
        if unsafe { IsDialogMessageW(b, &msg) }.as_bool() {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// The window's shortcuts, in step with its menus in vidfetch.rc.
fn shortcut(key: u16) -> Option<i32> {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    if down(VK_MENU) || !down(VK_CONTROL) {
        return None;
    }
    if down(VK_SHIFT) {
        return match key as u8 {
            b'L' => Some(IDM_CHANNELS),
            b'F' => Some(IDM_SEARCH_CHANNEL),
            _ => None,
        };
    }
    if key == VK_OEM_COMMA.0 {
        return Some(IDM_OPTIONS);
    }
    match key as u8 {
        b'N' => Some(IDM_ADD),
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

/// Closes the window, back to the main one.
fn close(hwnd: HWND, app: &mut App) {
    if let Some((_, stop)) = app.lookup.take() {
        stop.store(true, Ordering::Relaxed);
    }
    app.online.clear();
    app.browse = None;
    super::OVER_MAIN.with(|o| o.set(None));
    let main = main_of(hwnd, app);
    unsafe {
        // Enabled first, so Windows hands the main window the focus.
        let _ = EnableWindow(main, true);
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    match message {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            choose::watch(list(hwnd), IDM_COPY);
            0
        }
        WM_FOUND => {
            if let Some(app) = super::app(hwnd) {
                found(hwnd, app, lparam);
            }
            1
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let Some(app) = super::app(hwnd) else {
                return 0;
            };
            let command_id = match (id, code) {
                (IDC_STATUS, EN_SETFOCUS) => {
                    caret_to_start(hwnd, IDC_STATUS);
                    return 1;
                }
                (IDC_LIST, LBN_SELCHANGE) => {
                    name_enter(hwnd, app);
                    return 0;
                }
                (IDC_LIST, LBN_DBLCLK) => IDM_OPEN,
                (IDC_LIST, _) | (IDC_STATUS, _) => return 0,
                (IDC_OPEN, _) => IDM_OPEN,
                (i, _) if i == IDOK.0 => IDM_OPEN,
                (IDC_B_DOWNLOAD, _) => IDM_DOWNLOAD,
                (IDC_B_SEARCH, _) => IDM_SEARCH,
                (IDC_B_CLOSE, _) => IDM_CLOSE,
                (i, _) if i == IDCANCEL.0 => {
                    escape(hwnd, app);
                    return 1;
                }
                (i, 0 | 1) if lparam.0 == 0 => i,
                _ => return 0,
            };
            if command(hwnd, app, command_id) {
                1
            } else {
                0
            }
        }
        // Delete and Backspace in the list (LBS_WANTKEYBOARDINPUT).
        WM_VKEYTOITEM => {
            let key = (wparam.0 & 0xFFFF) as u16;
            let Some(app) = super::app(hwnd) else {
                return -1;
            };
            if key == VK_DELETE.0 {
                command(hwnd, app, IDM_DELETE);
            } else if key == VK_BACK.0 {
                back(hwnd, app);
            } else {
                return -1;
            }
            -2
        }
        WM_CONTEXTMENU => {
            if wparam.0 != list(hwnd).0 as usize {
                return 0;
            }
            if let Some(app) = super::app(hwnd) {
                context_menu(hwnd, app, lparam);
            }
            1
        }
        WM_INITMENUPOPUP => {
            if let Some(app) = super::app(hwnd) {
                init_menu(hwnd, app, HMENU(wparam.0 as *mut _));
            }
            0
        }
        WM_HELP => {
            help(hwnd);
            1
        }
        // Alt+F4 and the close button end VidFetch, as in the main window:
        // pressing it twice was confusing (milestone 13 test, section 8).
        // Escape goes back to the downloads.
        WM_CLOSE => {
            if let Some(app) = super::app(hwnd) {
                if GetKeyState(VK_ESCAPE.0 as i32) < 0 {
                    escape(hwnd, app);
                } else {
                    let main = main_of(hwnd, app);
                    let _ = PostMessageW(Some(main), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            1
        }
        WM_NCDESTROY => {
            // The app belongs to the main window.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            0
        }
        _ => 0,
    }
}

/// Escape: stops a lookup, else closes the window, from whichever list.
fn escape(hwnd: HWND, app: &mut App) {
    if stop_looking(hwnd, app) {
        if app.online.last().is_some_and(|o| o.loading) {
            back(hwnd, app);
        }
        return;
    }
    close(hwnd, app);
}

/// Stops the lookup going on, if any, and says so.
fn stop_looking(hwnd: HWND, app: &mut App) -> bool {
    let Some((_, stop)) = app.lookup.take() else {
        return false;
    };
    stop.store(true, Ordering::Relaxed);
    say(hwnd, "Stopped looking.");
    true
}

/// Starts `work` on a thread of its own, in place of any lookup going on.
fn look<F>(hwnd: HWND, app: &mut App, work: F)
where
    F: FnOnce(&AtomicBool) -> Option<Found> + Send + 'static,
{
    if let Some((_, stop)) = app.lookup.take() {
        stop.store(true, Ordering::Relaxed);
    }
    app.next_lookup += 1;
    let id = app.next_lookup;
    let stop = Arc::new(AtomicBool::new(false));
    app.lookup = Some((id, stop.clone()));
    // From the Play window, the main one hears, as that may go meanwhile.
    let to = if listen::window() == Some(hwnd) {
        app.play_lookup = Some(id);
        main_of(hwnd, app)
    } else {
        app.play_lookup = None;
        hwnd
    };
    let to = to.0 as isize;
    std::thread::spawn(move || {
        let Some(found) = work(&stop) else { return };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let raw = Box::into_raw(Box::new((id, found)));
        unsafe {
            if PostMessageW(
                Some(HWND(to as *mut _)),
                WM_FOUND,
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

/// Shows `o`, on top of what was shown, or in place of it when `replace`;
/// says `said`.
fn push(hwnd: HWND, app: &mut App, o: Online, replace: bool, said: &str) {
    keep_place(hwnd, app);
    if replace {
        app.online.pop();
    }
    app.online.push(o);
    show_top(hwnd, app);
    say(hwnd, said);
    focus(hwnd, IDC_LIST);
}

/// Shows an empty list of `shows` while it is looked up: in place of one of
/// the same kind.
fn waiting(hwnd: HWND, app: &mut App, shows: Shows, said: &str) {
    let replace = app.online.last().is_some_and(|o| {
        o.loading
            || (std::mem::discriminant(&o.shows) == std::mem::discriminant(&shows)
                && !matches!(shows, Shows::Related(..)))
    });
    push(
        hwnd,
        app,
        Online {
            shows,
            rows: Vec::new(),
            at: 0,
            loading: true,
        },
        replace,
        said,
    );
}

/// What was looked up has come: in place of the empty list waiting for it.
fn arrive(hwnd: HWND, app: &mut App, o: Online, said: &str) {
    let replace = app.online.last().is_some_and(|t| t.loading);
    push(hwnd, app, o, replace, said);
}

/// A lookup failed: the list waiting for it stays, empty, to go back from.
fn not_found(hwnd: HWND, app: &mut App, text: &str) {
    if let Some(o) = app.online.last_mut() {
        o.loading = false;
    }
    problem(hwnd, text);
}

/// Remembers which row is chosen in the list shown, to come back to it.
fn keep_place(hwnd: HWND, app: &mut App) {
    if let (Some(o), Some(at)) = (app.online.last_mut(), downloads::chosen(list(hwnd))) {
        o.at = at;
    }
}

/// Fills the list with the list on top, and names it.
fn show_top(hwnd: HWND, app: &App) {
    let Some(o) = app.online.last() else { return };
    let channel = !matches!(o.shows, Shows::Channel(_));
    let lines: Vec<String> = o.rows.iter().map(|r| r.line(channel)).collect();
    downloads::fill_lines(list(hwnd), &lines, o.at);
    set_text(hwnd, IDC_LIST_LABEL, &label(o));
    let t = wide(&title(o));
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
    }
    name_enter(hwnd, app);
}

/// The Enter button says what Enter does to the row chosen.
fn name_enter(hwnd: HWND, app: &App) {
    let text = if choose::several(list(hwnd)) {
        "&Play selected  Enter"
    } else {
        enter_words(top_row(app, downloads::chosen(list(hwnd))))
    };
    if get_text(hwnd, IDC_OPEN) != text {
        set_text(hwnd, IDC_OPEN, text);
    }
}

/// A label as it is read: no mnemonic, no colon.
fn spoken(label: &str) -> String {
    label
        .replace("&&", "\u{1}")
        .replace('&', "")
        .replace('\u{1}', "&")
        .trim_end_matches(':')
        .to_string()
}

/// Opens the YouTube window on its home, or goes back to it.
pub fn home(hwnd: HWND, app: &mut App) {
    open(hwnd, app, go_home);
}

/// Back to YouTube home, from however far in.
fn go_home(hwnd: HWND, app: &mut App) {
    if app.online.len() <= 1 {
        // Just opened, or there already: the window or list says itself.
        if app.online.len() == 1 {
            app.online[0].rows = home_rows(app);
            show_top(hwnd, app);
        }
        focus(hwnd, IDC_LIST);
        return;
    }
    stop_looking(hwnd, app);
    app.online.truncate(1);
    app.online[0].rows = home_rows(app);
    show_top(hwnd, app);
    say(hwnd, "YouTube home.");
    focus(hwnd, IDC_LIST);
}

/// Enter on a line of YouTube home.
fn go_to(hwnd: HWND, app: &mut App, place: Place) {
    match place {
        Place::Search => search(hwnd, app),
        Place::New => new_videos(hwnd, app),
        Place::Channels => your_channels(hwnd, app),
        Place::History => recently_played(hwnd, app),
        Place::Downloads => close(hwnd, app),
        Place::Address => {
            command(hwnd, app, IDM_ADD);
        }
        Place::SetUp => {
            command(hwnd, app, IDM_UPDATE_YTDLP);
        }
    }
}

/// Back one list; from the first, the window closes.
fn back(hwnd: HWND, app: &mut App) {
    app.online.pop();
    if app.online.is_empty() {
        close(hwnd, app);
        return;
    }
    if app.online.len() == 1 && matches!(app.online[0].shows, Shows::Home) {
        // What it counts may have changed meanwhile.
        app.online[0].rows = home_rows(app);
    }
    show_top(hwnd, app);
    let l = app.online.last().map(label).unwrap_or_default();
    say(hwnd, &format!("Back to {}", spoken(&l)));
    focus(hwnd, IDC_LIST);
}

/// A lookup has finished.
pub fn found(hwnd: HWND, app: &mut App, lparam: LPARAM) {
    let (id, found) = *unsafe { Box::from_raw(lparam.0 as *mut (u64, Found)) };
    if app.lookup.as_ref().is_none_or(|(n, _)| *n != id) {
        return;
    }
    app.lookup = None;
    // What is only to read shows over whichever window is in front: the Play
    // window, if that asked.
    let hwnd = match &found {
        Found::Describe { .. } | Found::Comments { .. } | Found::Transcript { .. } => {
            super::front(hwnd, app)
        }
        _ => hwnd,
    };
    match found {
        Found::Search {
            query,
            more,
            result,
            slow,
        } => searched(hwnd, app, query, more, result, slow),
        Found::New {
            videos,
            listed,
            failed,
        } => new_found(hwnd, app, videos, listed, failed),
        Found::Comments { name, result } => match result {
            Ok(text) => {
                listen::while_reading(|| {
                    message::comments(hwnd, &format!("Comments on {name}\n{text}"))
                });
                focus(hwnd, IDC_LIST);
            }
            Err(why) => problem(
                hwnd,
                &format!("The comments on {name} could not be loaded: {why}"),
            ),
        },
        Found::Transcript { name, result } => match result {
            Ok(text) => {
                listen::while_reading(|| message::transcript(hwnd, &format!("{name}\n\n{text}")));
                focus(hwnd, IDC_LIST);
            }
            Err(why) => problem(
                hwnd,
                &format!("No transcript is available for {name}: {why}"),
            ),
        },
        Found::Related {
            id,
            title,
            more,
            result,
        } => match result {
            Ok(r) if more => appended(hwnd, app, r),
            Ok(r) => related_found(hwnd, app, id, title, r),
            Err(why) => not_found(
                hwnd,
                app,
                &format!("The videos related to {title} could not be loaded: {why}"),
            ),
        },
        Found::ChannelSearch {
            channel,
            query,
            more,
            result,
        } => match result {
            Ok(r) if more => appended(hwnd, app, r),
            Ok(r) => channel_searched(hwnd, app, channel, query, r),
            Err(why) => not_found(
                hwnd,
                app,
                &format!("{} could not be searched: {why}", channel.name),
            ),
        },
        Found::Channel {
            channel,
            more,
            result,
        } => match result {
            Ok(r) if more => appended(hwnd, app, r),
            Ok(r) => channel_found(hwnd, app, channel, r),
            Err(why) => not_found(
                hwnd,
                app,
                &format!("The videos by {} could not be loaded: {why}", channel.name),
            ),
        },
        Found::Playlists { channel, result } => match result {
            Ok(list) => playlists_found(hwnd, app, channel, list),
            Err(why) => not_found(
                hwnd,
                app,
                &format!(
                    "The playlists by {} could not be loaded: {why}",
                    channel.name
                ),
            ),
        },
        Found::Playlist {
            playlist,
            more,
            result,
        } => match result {
            Ok(r) if more => appended(hwnd, app, r),
            Ok(r) => playlist_found(hwnd, app, playlist, r),
            Err(why) => not_found(
                hwnd,
                app,
                &format!(
                    "The videos by {} could not be loaded: {why}",
                    if playlist.title.is_empty() {
                        "that playlist"
                    } else {
                        &playlist.title
                    }
                ),
            ),
        },
        Found::OpenChannel(result) => match result {
            Ok((id, name)) => show_channel(hwnd, app, Channel::named(&id, &name)),
            Err(why) => not_found(
                hwnd,
                app,
                &format!("That channel could not be found: {why}"),
            ),
        },
        Found::Follow(result) => match result {
            Ok((id, name)) => follow(hwnd, app, id, name),
            Err(why) => problem(hwnd, &format!("The channel could not be followed: {why}")),
        },
        Found::Listen { url, name } => play_address(hwnd, app, url, name),
        Found::Unfollow(result) => match result {
            Ok((id, name)) => unfollow(hwnd, app, &Channel::named(&id, &name)),
            Err(why) => problem(hwnd, &format!("The channel could not be found: {why}")),
        },
        Found::Describe { name, result } => match result {
            Ok(text) => {
                listen::while_reading(|| message::description(hwnd, &text));
                focus(hwnd, IDC_LIST);
            }
            Err(why) => problem(
                hwnd,
                &format!("The description of {name} could not be loaded: {why}"),
            ),
        },
    }
}

fn problem(hwnd: HWND, text: &str) {
    set_text(hwnd, IDC_STATUS, "Stopped because of a problem.");
    message::problem(hwnd, text);
    focus(hwnd, IDC_LIST);
}

// ---------------------------------------------------------------- searching

fn check_query(text: &str) -> Option<String> {
    text.trim()
        .is_empty()
        .then(|| "Please type something to search for, such as Blender open movie.".to_string())
}

/// Ctrl+F: asks what to search for, and how, then searches, in the YouTube
/// window.
fn search(hwnd: HWND, app: &mut App) {
    let Some(query) = crate::searchbox::ask(hwnd, &app.last_search) else {
        say(hwnd, "Search cancelled.");
        focus(hwnd, IDC_LIST);
        return;
    };
    app.last_search = query.clone();
    open(hwnd, app, move |b, app| start_search(b, app, query));
}

fn start_search(hwnd: HWND, app: &mut App, query: Query) {
    waiting(
        hwnd,
        app,
        Shows::Search(query.clone()),
        &format!("Searching YouTube for {}.", query.text),
    );
    // yt-dlp can stand in only for a plain search for videos.
    let plain = query.what == SearchFor::Videos
        && query.sort == 0
        && query.uploaded == 0
        && query.length == 0;
    let exe = ytdlp::find().filter(|_| plain);
    look(hwnd, app, move |stop| {
        let direct = youtube::search(&query, None, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let worked = direct.as_ref().is_ok_and(|r| r.found() > 0);
        let (result, slow) = match (worked, exe) {
            (false, Some(exe)) => match ytdlp::search(&exe, &query.text, stop) {
                Ok(Some(videos)) => (
                    Ok(youtube::Results {
                        videos,
                        ..Default::default()
                    }),
                    true,
                ),
                Ok(None) => return None,
                Err(e) => (direct.and(Err(e)), true),
            },
            _ => (direct, false),
        };
        Some(Found::Search {
            query,
            more: false,
            result,
            slow,
        })
    });
}

/// Enter on "More": the next page of what is shown.
fn more(hwnd: HWND, app: &mut App, token: String) {
    let shows = app.online.last().map(|o| o.shows.clone());
    say(hwnd, "Loading more.");
    match shows {
        Some(Shows::Search(query)) => look(hwnd, app, move |stop| {
            let result = youtube::search(&query, Some(&token), stop);
            Some(Found::Search {
                query,
                more: true,
                result,
                slow: false,
            })
        }),
        Some(Shows::Channel(channel)) => look(hwnd, app, move |stop| {
            let result = youtube::channel_more(&channel, &token, stop);
            Some(Found::Channel {
                channel,
                more: true,
                result,
            })
        }),
        Some(Shows::Related(id, title)) => look(hwnd, app, move |stop| {
            let result = youtube::related(&id, Some(&token), stop);
            Some(Found::Related {
                id,
                title,
                more: true,
                result,
            })
        }),
        Some(Shows::ChannelSearch(channel, query)) => look(hwnd, app, move |stop| {
            let result = youtube::channel_search(&channel, &query, Some(&token), stop);
            Some(Found::ChannelSearch {
                channel,
                query,
                more: true,
                result,
            })
        }),
        Some(Shows::Playlist(playlist)) => look(hwnd, app, move |stop| {
            let result = youtube::playlist_videos(&playlist.id, Some(&token), stop);
            Some(Found::Playlist {
                playlist,
                more: true,
                result,
            })
        }),
        _ => {}
    }
}

/// More videos, at the end of the list shown.
fn appended(hwnd: HWND, app: &mut App, r: youtube::Results) {
    let Some(o) = app.online.last_mut() else {
        return;
    };
    o.rows.retain(|r| !matches!(r, Row::More(_)));
    // A channel's last line, its playlists, stays last.
    let last = o
        .rows
        .last()
        .is_some_and(|r| matches!(r, Row::Playlists(_)))
        .then(|| o.rows.pop())
        .flatten();
    let first = o.rows.len();
    let rows = rows_of(r);
    let n = rows.iter().filter(|r| !matches!(r, Row::More(_))).count();
    o.rows.extend(rows);
    o.rows.extend(last);
    o.at = first.min(o.rows.len().saturating_sub(1));
    show_top(hwnd, app);
    if n == 0 {
        say(hwnd, "There are no more results.");
    } else {
        say(
            hwnd,
            &format!(
                "{}, added at the end of the list.",
                count_of(n, "more result", "more results")
            ),
        );
    }
    focus(hwnd, IDC_LIST);
}

/// The number at the start of a playlist's count, "95 videos".
fn count_in(count: &str) -> Option<usize> {
    count
        .split_whitespace()
        .next()?
        .replace(',', "")
        .parse()
        .ok()
}

/// The rows for what YouTube found, with More last.
fn rows_of(r: youtube::Results) -> Vec<Row> {
    let mut rows: Vec<Row> = r
        .channels
        .iter()
        .map(|(id, name)| Row::Channel(Channel::named(id, name)))
        .collect();
    rows.extend(r.videos.into_iter().map(|v| Row::Video { v, new: false }));
    rows.extend(r.playlists.into_iter().map(Row::Playlist));
    rows.extend(r.more.map(Row::More));
    rows
}

fn searched(
    hwnd: HWND,
    app: &mut App,
    query: Query,
    more: bool,
    result: Result<youtube::Results, String>,
    slow: bool,
) {
    let r = match result {
        Ok(r) => r,
        Err(why) => {
            not_found(
                hwnd,
                app,
                &format!("The YouTube search for {} failed: {why}", query.text),
            );
            return;
        }
    };
    if more {
        appended(hwnd, app, r);
        return;
    }
    if r.found() == 0 {
        if let Some(o) = app.online.last_mut() {
            o.loading = false;
        }
        say(
            hwnd,
            &format!(
                "YouTube found nothing for {}. Press Ctrl+F to search again.",
                query.text
            ),
        );
        return;
    }
    let n = r.found();
    let what = match query.what {
        SearchFor::Videos => count_of(n, "video", "videos"),
        SearchFor::Channels => count_of(n, "channel", "channels"),
        SearchFor::Playlists => count_of(n, "playlist", "playlists"),
    };
    let keys = if query.what == SearchFor::Videos {
        " Press Enter to play one, or Ctrl+D to download it."
    } else {
        " Press Enter to open one."
    };
    let text = query.text.clone();
    let slow = if slow {
        " YouTube did not respond, so these results come from yt-dlp."
    } else {
        ""
    };
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::Search(query.clone()),
            rows: rows_of(r),
            at: 0,
            loading: false,
        },
        &format!("{what} found for {text}.{keys}{slow}"),
    );
}

/// The videos YouTube suggests beside one.
fn show_related(hwnd: HWND, app: &mut App, id: String, title: String) {
    waiting(
        hwnd,
        app,
        Shows::Related(id.clone(), title.clone()),
        &format!("Loading videos related to {title}."),
    );
    look(hwnd, app, move |stop| {
        let result = youtube::related(&id, None, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Related {
            id,
            title,
            more: false,
            result,
        })
    });
}

fn related_found(hwnd: HWND, app: &mut App, id: String, title: String, r: youtube::Results) {
    let n = r.found();
    let said = format!(
        "{} related to {title}. Press Enter to play one, Ctrl+R for videos related to it, or \
         Backspace to go back.",
        count_of(n, "video", "videos")
    );
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::Related(id, title),
            rows: rows_of(r),
            at: 0,
            loading: false,
        },
        &said,
    );
}

/// Asks what to look for in `channel`, then searches it.
fn search_channel(hwnd: HWND, app: &mut App, channel: Channel) {
    let label = format!("&Search {} for:", plain(&channel.name));
    let Some(query) = crate::namebox::ask(
        hwnd,
        "Search this channel - VidFetch",
        &label,
        "",
        check_query,
    ) else {
        say(hwnd, "Search cancelled.");
        focus(hwnd, IDC_LIST);
        return;
    };
    let query = query.trim().to_string();
    waiting(
        hwnd,
        app,
        Shows::ChannelSearch(channel.clone(), query.clone()),
        &format!("Searching {} for {query}.", channel.name),
    );
    look(hwnd, app, move |stop| {
        let result = youtube::channel_search(&channel, &query, None, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::ChannelSearch {
            channel,
            query,
            more: false,
            result,
        })
    });
}

fn channel_searched(
    hwnd: HWND,
    app: &mut App,
    channel: Channel,
    query: String,
    r: youtube::Results,
) {
    if r.found() == 0 {
        if let Some(o) = app.online.last_mut() {
            o.loading = false;
        }
        say(
            hwnd,
            &format!("No videos by {} match {query}.", channel.name),
        );
        return;
    }
    let said = format!(
        "{} by {} found for {query}.",
        count_of(r.found(), "video", "videos"),
        channel.name
    );
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::ChannelSearch(channel, query),
            rows: rows_of(r),
            at: 0,
            loading: false,
        },
        &said,
    );
}

/// Fetches a video's comments, to read in a window of their own.
fn show_comments(hwnd: HWND, app: &mut App, id: String, name: String) {
    say(hwnd, &format!("Loading comments on {name}."));
    look(hwnd, app, move |stop| {
        let result = youtube::comments(&id, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Comments { name, result })
    });
}

/// Fetches a video's captions as text, without downloading the video.
fn show_transcript(hwnd: HWND, app: &mut App, id: String, name: String) {
    say(
        hwnd,
        &format!("Loading the transcript of {name}.{}", first_ytdlp()),
    );
    look(hwnd, app, move |stop| {
        let exe = match ytdlp_exe(stop) {
            Ok(exe) => exe,
            Err(_) if stop.load(Ordering::Relaxed) => return None,
            Err(why) => {
                return Some(Found::Transcript {
                    name,
                    result: Err(why),
                })
            }
        };
        let url = format!("https://www.youtube.com/watch?v={id}");
        let dir = std::env::temp_dir().join(format!("vidfetch-transcript-{id}"));
        let _ = std::fs::create_dir_all(&dir);
        let got = ytdlp::captions(&exe, &url, &dir, stop);
        if stop.load(Ordering::Relaxed) {
            let _ = std::fs::remove_dir_all(&dir);
            return None;
        }
        let result = match got {
            Ok(Some((file, _))) => std::fs::read_to_string(&file)
                .map(|t| crate::captions::as_text(&crate::captions::parse(&t)))
                .map_err(|e| e.to_string()),
            Ok(None) => Err("this video has no captions in any language.".to_string()),
            Err(e) => Err(e),
        };
        let _ = std::fs::remove_dir_all(&dir);
        Some(Found::Transcript { name, result })
    });
}

// ---------------------------------------------------------------- listening

/// The address of a video's sound, found on a thread, or at once if it was
/// found lately: about half a second from YouTube itself, or about 4
/// seconds through yt-dlp.
fn sound_of(sounds: &Sounds, url: &str) -> mpsc::Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel();
    let sounds = sounds.clone();
    let url = url.to_string();
    std::thread::spawn(move || {
        let _ = tx.send(find_sound(&sounds, &url));
    });
    rx
}

/// Finds the next one's sound while this one plays, so it starts at once.
fn prefetch(sounds: &Sounds, url: &str) {
    let fresh = match sounds.lock().unwrap().get(url) {
        Some(Sound::Finding) => true,
        Some(Sound::Found(_, when)) => when.elapsed() < FRESH,
        None => false,
    };
    if !fresh {
        let sounds = sounds.clone();
        let url = url.to_string();
        std::thread::spawn(move || {
            let _ = find_sound(&sounds, &url);
        });
    }
}

/// yt-dlp, fetched first if there is none; for a thread to call.
fn ytdlp_exe(stop: &AtomicBool) -> Result<PathBuf, String> {
    match ytdlp::get(stop, &mut |_, _| {}) {
        Ok(Some(exe)) => Ok(exe),
        Ok(None) => Err("it was stopped.".into()),
        Err(why) => Err(format!(
            "yt-dlp is needed for this, and could not be downloaded: {why}"
        )),
    }
}

/// Said when yt-dlp has to be fetched before what was asked for.
fn first_ytdlp() -> &'static str {
    if ytdlp::find().is_some() {
        ""
    } else {
        " VidFetch is downloading yt-dlp first, which may take a minute."
    }
}

/// The video id of a YouTube address; None for other sites.
fn youtube_id(url: &str) -> Option<String> {
    ytdlp::video_id(url).filter(|_| ytdlp::is_youtube(url))
}

fn find_sound(sounds: &Sounds, url: &str) -> Result<String, String> {
    let started = Instant::now();
    loop {
        {
            let mut all = sounds.lock().unwrap();
            match all.get(url) {
                Some(Sound::Found(a, when)) if when.elapsed() < FRESH => return Ok(a.clone()),
                // Another thread is finding it: wait for that.
                Some(Sound::Finding) if started.elapsed() < Duration::from_secs(60) => {}
                _ => {
                    all.insert(url.to_string(), Sound::Finding);
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Straight from YouTube, in about half a second; yt-dlp if that fails.
    let video = youtube_id(url);
    let direct = match video.as_deref() {
        Some(id) => youtube::sound(id, &AtomicBool::new(false)),
        None => Err(String::new()),
    };
    let r = direct.or_else(|_| {
        let stop = AtomicBool::new(false);
        let exe = ytdlp_exe(&stop)?;
        ytdlp::sound_address(&exe, url, &stop)
            .and_then(|a| a.ok_or_else(|| "it was stopped.".to_string()))
    });
    let mut all = sounds.lock().unwrap();
    match &r {
        Ok(a) => {
            if let Some(id) = &video {
                crate::stream::belongs_to(a, id);
            }
            all.insert(url.to_string(), Sound::Found(a.clone(), Instant::now()));
        }
        Err(_) => {
            all.remove(url);
        }
    }
    r
}

/// Where a row is remembered (places.rs), if it can be played.
fn play_key(row: &Row) -> Option<String> {
    match (row.video(), row) {
        (Some(v), _) => Some(places::of_video(&v.id)),
        (None, Row::Played(p)) => Some(p.key.clone()),
        _ => None,
    }
}

/// Whether the Play window can go on to a row: not a download whose file has
/// gone.
fn can_step(row: &Row) -> bool {
    row.playable()
        && match (row.video(), row) {
            (None, Row::Played(p)) => std::path::Path::new(&p.key).exists(),
            _ => true,
        }
}

/// What the Play window needs for the row at `i` in `rows`: a video's sound
/// comes from YouTube, a download's from its file. The next video's sound is
/// found meanwhile.
fn track_at(main: HWND, sounds: &Sounds, rows: &[Row], i: usize) -> Option<listen::Track> {
    let row = rows.get(i)?;
    let has_next = rows[i + 1..].iter().any(can_step);
    let has_previous = rows[..i].iter().any(can_step);
    let next = rows[i + 1..]
        .iter()
        .find(|r| can_step(r))
        .and_then(Row::video);
    if let Some(n) = next {
        prefetch(sounds, &n.url());
    }
    let key = play_key(row)?;
    if let Some(v) = row.video() {
        history::record(&key, &v.title);
        let url = v.url();
        return Some(listen::Track {
            source: listen::Source::Coming(sound_of(sounds, &url)),
            name: v.title.clone(),
            key,
            video: Some(v.id.clone()),
            page: Some(url),
            file: None,

            has_next,
            has_previous,
            download: Some(Box::new(move || download_video(main, &v))),
        });
    }
    let Row::Played(p) = row else {
        return None;
    };
    history::record(&p.key, &p.name);
    let path = PathBuf::from(&p.key);
    Some(listen::Track {
        source: listen::Source::Ready(p.key.clone()),
        name: p.name.clone(),
        key,
        video: library::video_of(Config::past_path().as_deref(), &path),
        page: None,
        file: Some(path),

        has_next,
        has_previous,
        download: None,
    })
}

/// Enter on a video, or on something played lately: the Play window, which
/// goes on through the list with Page Down and Page Up. It keeps its own copy
/// of the list, as this window may show another, or close, once the Play
/// window is left.
fn play_row(hwnd: HWND, app: &mut App, i: usize) {
    if let Some(Row::Played(p)) = top_row(app, Some(i)) {
        if p.video().is_none() && !std::path::Path::new(&p.key).exists() {
            let p = p.clone();
            match page_of(&p) {
                Some(url) => download_gone(hwnd, &PathBuf::from(&p.key), &p.name, url),
                None => search_for_gone(hwnd, app, &p.name),
            }
            return;
        }
    }
    let Some(o) = app.online.last() else { return };
    play_from(hwnd, app, o.rows.clone(), i, false);
}

/// The same, among `rows`; `chosen`: the user chose just those, which play one
/// after another whether or not continuous play is on.
fn play_from(hwnd: HWND, app: &mut App, rows: Vec<Row>, i: usize, chosen: bool) {
    let Some(key) = rows.get(i).and_then(play_key) else {
        return;
    };
    if !chosen && listen::playing_now(&key) {
        listen::back_to();
        return;
    }
    listen::stop();
    let (main, sounds) = (main_of(hwnd, app), app.sounds.clone());
    let Some(track) = track_at(main, &sounds, &rows, i) else {
        return;
    };
    let mut at = i;
    let step = move |next: bool| -> Option<listen::Track> {
        let to = if next {
            (at + 1..rows.len()).find(|&i| can_step(&rows[i]))
        } else {
            (0..at).rev().find(|&i| can_step(&rows[i]))
        }?;
        at = to;
        follow_row(main, play_key(&rows[to]));
        track_at(main, &sounds, &rows, to)
    };
    listen::show(
        main,
        listen::Listen {
            track,
            speed: app.cfg.speed,
            play_next: app.cfg.play_next || chosen,
            cut_silence: app.cfg.cut_silence,
            step: Some(Box::new(step)),
        },
    );
}

/// Chooses the row that plays now in the list shown, until the Play window
/// is left.
fn follow_row(main: HWND, key: Option<String>) {
    if !listen::follows() {
        return;
    }
    let Some(app) = (unsafe { super::app(main) }) else {
        return;
    };
    let (Some(b), Some(o)) = (app.browse, app.online.last()) else {
        return;
    };
    if let Some(i) = o.rows.iter().position(|r| play_key(r) == key) {
        choose::go_to(list(b), i);
        name_enter(b, app);
    }
}

/// Enter on something played whose file has gone, and its address with it:
/// offers to look for it on YouTube.
fn search_for_gone(hwnd: HWND, app: &mut App, name: &str) {
    if message::ask(
        hwnd,
        &format!(
            "{name} is no longer on this computer, and its original web address is not known. \
             Search YouTube for it?"
        ),
        "&Search YouTube",
        "&Cancel",
        true,
    ) {
        start_search(
            hwnd,
            app,
            Query {
                text: name.to_string(),
                ..Query::default()
            },
        );
    } else {
        say(hwnd, "Search cancelled.");
        focus(hwnd, IDC_LIST);
    }
}

/// Enter on a download whose file has gone: offers to download it again,
/// if VidFetch knows where it came from (log entry 5, Q3).
pub fn download_gone_file(hwnd: HWND, path: &std::path::Path, name: &str) {
    let source = Config::past_path().and_then(|r| library::source_of(&r, path));
    let Some(url) = source else {
        say(
            hwnd,
            &format!(
                "{name} is no longer on this computer, and its original web address is not known. \
                 Press Delete to remove it from this list."
            ),
        );
        return;
    };
    download_gone(hwnd, path, name, url);
}

fn download_gone(hwnd: HWND, path: &std::path::Path, name: &str, url: String) {
    if !message::ask(
        hwnd,
        &format!("{name} is no longer on this computer. Download it again?"),
        "&Download again",
        "&Cancel",
        true,
    ) {
        say(hwnd, "Download cancelled.");
        focus(hwnd, IDC_LIST);
        return;
    }
    let Some(app) = (unsafe { super::app(hwnd) }) else {
        return;
    };
    let main = main_of(hwnd, app);
    let folder = path
        .parent()
        .filter(|f| f.is_dir())
        .map(PathBuf::from)
        .unwrap_or_else(|| app.cfg.download_folder());
    HUSH.with(|h| h.set(true));
    submit(main, app, url, false, None, folder, Some(name.to_string()));
    HUSH.with(|h| h.set(false));
    say(hwnd, &get_text(main, IDC_STATUS));
    focus(hwnd, IDC_LIST);
}

/// Listen without downloading, from New download or a copied address: its
/// name is found first, while its sound is found alongside.
pub fn listen_address(hwnd: HWND, app: &mut App, url: String) {
    if ytdlp::is_youtube(&url) && ytdlp::video_id(&url).is_none() {
        open_address(hwnd, app, url);
        return;
    }
    let url = match ytdlp::video_id(&url).filter(|_| ytdlp::is_youtube(&url)) {
        Some(id) => format!("https://www.youtube.com/watch?v={id}"),
        None => url,
    };
    // A YouTube video needs no yt-dlp: its sound and name come from YouTube.
    let video = youtube_id(&url);
    let first = if video.is_none() { first_ytdlp() } else { "" };
    say(hwnd, &format!("Please wait.{first}"));
    prefetch(&app.sounds, &url);
    look(hwnd, app, move |stop| {
        let name = video
            .and_then(|id| youtube::details(&id, stop).ok())
            .map(|d| d.title)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                ytdlp_exe(stop)
                    .ok()
                    .and_then(|exe| ytdlp::title(&exe, &url, false, stop))
            })
            .unwrap_or_else(|| url.clone());
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Listen { url, name })
    });
}

/// A playlist's or channel's address: opens its list of videos in the YouTube
/// window, to play or download from (milestone 6 test, 3.4).
fn open_address(hwnd: HWND, app: &mut App, url: String) {
    if let Some(id) = ytdlp::list_id(&url) {
        let playlist = Playlist {
            id,
            ..Playlist::default()
        };
        open(hwnd, app, move |b, app| show_playlist(b, app, playlist));
        return;
    }
    open(hwnd, app, move |b, app| {
        waiting(
            b,
            app,
            Shows::Channel(Channel::named("", "the channel")),
            "Looking up the channel.",
        );
        look(b, app, move |stop| {
            let r = youtube::channel_of(&url, stop);
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            Some(Found::OpenChannel(r))
        });
    });
}

/// Plays one web address, on its own.
fn play_address(hwnd: HWND, app: &mut App, url: String, name: String) {
    let video = youtube_id(&url);
    let key = match &video {
        Some(id) => places::of_video(id),
        None => url.clone(),
    };
    if listen::playing_now(&key) {
        listen::back_to();
        return;
    }
    if video.is_some() {
        history::record(&key, &name);
    }
    let main = main_of(hwnd, app);
    let address = url.clone();
    let track = listen::Track {
        source: listen::Source::Coming(sound_of(&app.sounds, &url)),
        name,
        key,
        video,
        page: Some(url),
        file: None,
        has_next: false,
        has_previous: false,
        download: Some(Box::new(move || download_address(main, &address))),
    };
    listen::show(
        main,
        listen::Listen {
            track,
            speed: app.cfg.speed,
            play_next: app.cfg.play_next,
            cut_silence: app.cfg.cut_silence,
            step: None,
        },
    );
}

/// Ctrl+D while listening to a web address; what to say.
fn download_address(hwnd: HWND, url: &str) -> String {
    let Some(app) = (unsafe { super::app(hwnd) }) else {
        return String::new();
    };
    let main = main_of(hwnd, app);
    if !download_again(main, app, url) {
        return "Download cancelled.".into();
    }
    let folder = app.cfg.download_folder();
    HUSH.with(|h| h.set(true));
    submit(main, app, url.to_string(), false, None, folder, None);
    HUSH.with(|h| h.set(false));
    get_text(main, IDC_STATUS)
}

/// Ctrl+H: what was played lately.
fn recently_played(hwnd: HWND, app: &mut App) {
    learn_sources();
    let all = history::settled(youtube_id);
    if all.is_empty() {
        say(
            hwnd,
            "You have not played anything yet. Everything you play is listed here, along with the \
             point where you stopped.",
        );
        return;
    }
    open(hwnd, app, move |b, app| {
        let n = all.len();
        let replace = matches!(app.online.last().map(|o| &o.shows), Some(Shows::History));
        push(
            b,
            app,
            Online {
                shows: Shows::History,
                rows: all.into_iter().map(Row::Played).collect(),
                at: 0,
                loading: false,
            },
            replace,
            &format!(
                "{}, newest first. Press Enter to resume where you stopped, or Delete to remove \
                 an item from the list.",
                count_of(n, "recently played item", "recently played items")
            ),
        );
    });
}

// ---------------------------------------------------------------- downloading

/// Downloads `v` with the options as they stand, into the category shown,
/// now or in its turn; what to say, which the window in front says.
pub fn download_video(hwnd: HWND, v: &Video) -> String {
    let Some(app) = (unsafe { super::app(hwnd) }) else {
        return String::new();
    };
    let owner = unsafe { GetForegroundWindow() };
    let lines = job::past_lines(app.cfg.format, app.cfg.lines);
    if let Some(file) =
        Config::past_path().and_then(|r| library::already(&r, &v.id, app.cfg.format.word(), lines))
    {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !message::ask(
            owner,
            &format!(
                "You have already downloaded this at the same quality, as {name}. Download \
                it again?"
            ),
            "&Download again",
            "&Cancel",
            false,
        ) {
            return "Download cancelled.".into();
        }
    }
    let main = main_of(hwnd, app);
    let folder = app.cfg.download_folder();
    HUSH.with(|h| h.set(true));
    let title = Some(v.title.clone());
    submit(main, app, v.url(), false, None, folder, title);
    HUSH.with(|h| h.set(false));
    get_text(main, IDC_STATUS)
}

/// Ctrl+D with several chosen: every video among them, and every playlist
/// and channel whole, one after another. Asks once about those already here,
/// and once about whole playlists.
fn download_several(hwnd: HWND, app: &mut App, rows: &[Row]) {
    let (mut videos, mut whole, mut live) = (Vec::new(), Vec::new(), 0);
    for row in rows {
        match row {
            Row::Video { v, .. } if is_live(v) => live += 1,
            Row::Channel(c) | Row::Playlists(c) => whole.push((c.videos_url(), c.name.clone())),
            Row::Playlist(p) => whole.push((p.url(), p.title.clone())),
            row => videos.extend(row.video().map(|v| (v.id.clone(), v.url(), v.title))),
        }
    }
    let lines = job::past_lines(app.cfg.format, app.cfg.lines);
    let format = app.cfg.format.word();
    let here = |id: &str| {
        Config::past_path().is_some_and(|r| library::already(&r, id, format, lines).is_some())
    };
    let old = videos.iter().filter(|v| here(&v.0)).count();
    if old > 0 {
        let again = if old == videos.len() {
            format!("You have already downloaded all {old} selected videos at this quality.")
        } else {
            format!(
                "You have already downloaded {old} of the {} selected videos at this quality.",
                videos.len()
            )
        };
        if !message::ask(
            hwnd,
            &format!("{again} Download them again, or skip them?"),
            "&Download them again",
            "&Skip them",
            false,
        ) {
            videos.retain(|v| !here(&v.0));
        }
    }
    if !whole.is_empty()
        && !message::ask(
            hwnd,
            &format!(
                "Download every video from each of the following? Each will have its own folder. \
                 A channel can contain hundreds of videos.\n\n{}",
                whole
                    .iter()
                    .map(|w| w.1.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            "&Download all",
            "&Skip them",
            false,
        )
    {
        whole.clear();
    }
    let asked = videos.len() + whole.len();
    let main = main_of(hwnd, app);
    let waiting = |app: &App| app.queue.len() + usize::from(app.current.is_some());
    let before = waiting(app);
    HUSH.with(|h| h.set(true));
    let all = videos
        .into_iter()
        .map(|(_, url, title)| (url, title, false))
        .chain(whole.into_iter().map(|(url, title)| (url, title, true)));
    for (url, title, whole) in all {
        let folder = app.cfg.download_folder();
        submit(main, app, url, whole, None, folder, Some(title));
    }
    HUSH.with(|h| h.set(false));
    let added = waiting(app).saturating_sub(before);
    let mut said = if added == 0 {
        "There is nothing to download.".to_string()
    } else {
        format!(
            "{} added to the queue. To view the queue, press Ctrl+Q in the main window.",
            count(added)
        )
    };
    if asked > added {
        said += &format!(" {} already in the queue.", asked - added);
    }
    if live > 0 {
        said += &format!(
            " {} skipped, as live streams cannot be downloaded.",
            count_of(live, "live stream", "live streams")
        );
    }
    say(hwnd, &said);
    focus(hwnd, IDC_LIST);
}

/// Asks, then downloads every video of `url`, a channel's or a playlist's,
/// into a folder of its own.
fn download_all(hwnd: HWND, app: &mut App, url: String, question: &str) {
    if !message::ask(hwnd, question, "&Download all", "&Cancel", false) {
        say(hwnd, "Download cancelled.");
        focus(hwnd, IDC_LIST);
        return;
    }
    let main = main_of(hwnd, app);
    let folder = app.cfg.download_folder();
    HUSH.with(|h| h.set(true));
    submit(main, app, url, true, None, folder, None);
    HUSH.with(|h| h.set(false));
    say(hwnd, &get_text(main, IDC_STATUS));
    focus(hwnd, IDC_LIST);
}

// ---------------------------------------------------------------- channels

const NO_CHANNELS: &str = "You are not following any channels yet. To follow one, open the \
    context menu of a video or a download, or paste the channel's address into New download, \
    Ctrl+N.";

/// Ctrl+L: what is new from the channels followed.
fn new_videos(hwnd: HWND, app: &mut App) {
    if app.channels.is_empty() {
        say(hwnd, NO_CHANNELS);
        return;
    }
    open(hwnd, app, |b, app| {
        let list = app.channels.clone();
        waiting(
            b,
            app,
            Shows::New,
            &format!(
                "Checking your {} for new videos.",
                count_of(list.len(), "channel", "channels")
            ),
        );
        look(b, app, move |stop| {
            let mut videos = Vec::new();
            let mut listed = Vec::new();
            let mut failed = Vec::new();
            for group in list.chunks(AT_ONCE) {
                let got: Vec<Result<(String, Vec<Video>), String>> = std::thread::scope(|sc| {
                    let threads: Vec<_> = group
                        .iter()
                        .map(|c| sc.spawn(move || youtube::channel_videos(&c.id, stop)))
                        .collect();
                    threads
                        .into_iter()
                        .map(|t| t.join().unwrap_or_else(|_| Err("it failed".into())))
                        .collect()
                });
                if stop.load(Ordering::Relaxed) {
                    return None;
                }
                for (c, r) in group.iter().zip(got) {
                    match r {
                        Ok((name, vs)) => {
                            listed.push((
                                c.id.clone(),
                                name,
                                vs.iter().map(|v| v.id.clone()).collect(),
                            ));
                            videos.extend(vs.into_iter().map(|v| {
                                let new = c.is_new(&v.id, v.published);
                                (v, new)
                            }));
                        }
                        Err(e) => failed.push(format!("{}: {e}", c.name)),
                    }
                }
            }
            videos.sort_by_key(|(v, _)| std::cmp::Reverse(v.published));
            Some(Found::New {
                videos,
                listed,
                failed,
            })
        });
    });
}

fn new_found(
    hwnd: HWND,
    app: &mut App,
    videos: Vec<(Video, bool)>,
    listed: Vec<(String, String, Vec<String>)>,
    failed: Vec<String>,
) {
    let fresh = videos.iter().filter(|(_, new)| *new).count();
    let total = videos.len();
    let channels = count_of(app.channels.len(), "channel", "channels");
    // Looked at now: next time, new is what was not listed this time.
    let now = youtube::now();
    for (id, name, ids) in listed {
        if let Some(c) = app.channels.iter_mut().find(|c| c.id == id) {
            c.looked_at(now, ids);
            if !name.is_empty() {
                c.name = name;
            }
        }
    }
    channels::save(&app.channels);
    let mut said = match fresh {
        0 => format!(
            "There is nothing new since you last checked. Showing the latest {} from your \
             {channels}, newest first.",
            count_of(total, "video", "videos")
        ),
        n => format!(
            "{} since you last checked your {channels}. Showing {total} in all, newest first.",
            count_of(n, "new video", "new videos")
        ),
    };
    if !failed.is_empty() {
        said += &format!(" These could not be checked: {}.", failed.join("; "));
    }
    let rows = videos
        .into_iter()
        .map(|(v, new)| Row::Video { v, new })
        .collect();
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::New,
            rows,
            at: 0,
            loading: false,
        },
        &said,
    );
}

/// Ctrl+Shift+L: the channels followed.
fn your_channels(hwnd: HWND, app: &mut App) {
    if app.channels.is_empty() {
        say(hwnd, NO_CHANNELS);
        return;
    }
    open(hwnd, app, |b, app| {
        let rows = app.channels.iter().cloned().map(Row::Channel).collect();
        let replace = matches!(app.online.last().map(|o| &o.shows), Some(Shows::Channels));
        let said = format!(
            "You follow {}. Press Enter to view a channel's latest videos, or Delete to unfollow \
             it.",
            count_of(app.channels.len(), "channel", "channels")
        );
        push(
            b,
            app,
            Online {
                shows: Shows::Channels,
                rows,
                at: 0,
                loading: false,
            },
            replace,
            &said,
        );
    });
}

/// A channel's latest videos, and a line for its playlists.
fn show_channel(hwnd: HWND, app: &mut App, channel: Channel) {
    waiting(
        hwnd,
        app,
        Shows::Channel(channel.clone()),
        &format!("Loading the latest videos by {}.", channel.name),
    );
    look(hwnd, app, move |stop| {
        let result = youtube::channel_page(&channel.id, stop).map(|(_, r)| r);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Channel {
            channel,
            more: false,
            result,
        })
    });
}

fn channel_found(hwnd: HWND, app: &mut App, channel: Channel, r: youtube::Results) {
    let followed = app.channels.iter().any(|c| c.id == channel.id);
    let said = format!(
        "The latest {} by {}, newest first. {}The last line opens the channel's playlists.{}",
        count_of(r.videos.len(), "video", "videos"),
        channel.name,
        if r.more.is_some() {
            "Choose More, near the end, to load older videos. "
        } else {
            ""
        },
        if followed {
            ""
        } else {
            " You are not following this channel. To follow it, use the context menu."
        }
    );
    let mut rows = rows_of(r);
    rows.push(Row::Playlists(channel.clone()));
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::Channel(channel),
            rows,
            at: 0,
            loading: false,
        },
        &said,
    );
}

/// A channel's playlists (milestone 4 test, section 4).
fn show_playlists(hwnd: HWND, app: &mut App, channel: Channel) {
    waiting(
        hwnd,
        app,
        Shows::Playlists(channel.clone()),
        &format!("Loading the playlists by {}.", channel.name),
    );
    look(hwnd, app, move |stop| {
        let result = youtube::channel_playlists(&channel.id, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Playlists { channel, result })
    });
}

fn playlists_found(hwnd: HWND, app: &mut App, channel: Channel, list: Vec<Playlist>) {
    if list.is_empty() {
        if let Some(o) = app.online.last_mut() {
            o.loading = false;
        }
        say(
            hwnd,
            &format!(
                "{} has no playlists. Press Backspace to go back.",
                channel.name
            ),
        );
        return;
    }
    let said = format!(
        "{} by {}. Press Enter to view a playlist's videos, or Ctrl+D to download the whole \
         playlist.",
        count_of(list.len(), "playlist", "playlists"),
        channel.name
    );
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::Playlists(channel),
            rows: list.into_iter().map(Row::Playlist).collect(),
            at: 0,
            loading: false,
        },
        &said,
    );
}

/// A playlist's videos, in its order.
fn show_playlist(hwnd: HWND, app: &mut App, playlist: Playlist) {
    waiting(
        hwnd,
        app,
        Shows::Playlist(playlist.clone()),
        &if playlist.title.is_empty() {
            "Loading the playlist.".to_string()
        } else {
            format!("Loading the videos in {}.", playlist.title)
        },
    );
    look(hwnd, app, move |stop| {
        let result = youtube::playlist_videos(&playlist.id, None, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Playlist {
            playlist,
            more: false,
            result,
        })
    });
}

fn playlist_found(hwnd: HWND, app: &mut App, mut playlist: Playlist, mut r: youtube::Results) {
    if playlist.title.is_empty() {
        playlist.title = std::mem::take(&mut r.title);
    }
    let n = r.videos.len();
    // YouTube offers a next page even when every video is listed.
    if count_in(&playlist.count).is_some_and(|all| n >= all) {
        r.more = None;
    }
    let more = if r.more.is_some() {
        " Choose More, at the end, to load the rest."
    } else {
        ""
    };
    let said = format!(
        "{} in the playlist {}, in playlist order. Press Enter to play one, or Ctrl+D to download \
         it.{more}",
        count_of(n, "video", "videos"),
        playlist.title
    );
    arrive(
        hwnd,
        app,
        Online {
            shows: Shows::Playlist(playlist),
            rows: rows_of(r),
            at: 0,
            loading: false,
        },
        &said,
    );
}

/// Follows the channel `id`, called `name`.
fn follow(hwnd: HWND, app: &mut App, id: String, name: String) {
    if let Some(c) = app.channels.iter().find(|c| c.id == id) {
        say(hwnd, &format!("You are already following {}.", c.name));
        return;
    }
    let mut c = Channel::named(&id, &name);
    c.looked = youtube::now();
    app.channels.push(c);
    channels::save(&app.channels);
    refill_channels(hwnd, app);
    say(
        hwnd,
        &format!(
            "You are now following {name}. Press Ctrl+L for new videos from your channels, or \
             Ctrl+Shift+L for the list of channels."
        ),
    );
}

/// Follows the channel of an address typed in New download.
pub fn follow_address(hwnd: HWND, app: &mut App, url: String) {
    say(hwnd, "Looking up the channel.");
    look(hwnd, app, move |stop| {
        let r = youtube::channel_of(&url, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Follow(r))
    });
}

/// Follows the channel of a video, found by its id.
fn follow_video(hwnd: HWND, app: &mut App, id: String, name: &str) {
    say(hwnd, &format!("Looking up the channel for {name}."));
    look(hwnd, app, move |stop| {
        let r = youtube::details(&id, stop).map(|d| (d.channel_id, d.channel));
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Follow(r))
    });
}

/// Asks, then stops following all of `cs`.
fn unfollow_several(hwnd: HWND, app: &mut App, cs: &[Channel]) {
    let names: Vec<&str> = cs.iter().map(|c| c.name.as_str()).collect();
    if !message::ask(
        hwnd,
        &format!(
            "Unfollow these {} channels? Your downloads from them will be kept.\n\n{}",
            cs.len(),
            names.join("\n")
        ),
        "&Unfollow them",
        "&Keep following",
        false,
    ) {
        say(hwnd, "You are still following these channels.");
        focus(hwnd, IDC_LIST);
        return;
    }
    app.channels.retain(|x| !cs.iter().any(|c| c.id == x.id));
    channels::save(&app.channels);
    refill_channels(hwnd, app);
    say(
        hwnd,
        &format!(
            "You have unfollowed {} channels. You now follow {}.",
            cs.len(),
            count_of(app.channels.len(), "channel", "channels")
        ),
    );
    focus(hwnd, IDC_LIST);
}

/// Asks, then stops following `c`.
fn unfollow(hwnd: HWND, app: &mut App, c: &Channel) {
    if !app.channels.iter().any(|x| x.id == c.id) {
        say(hwnd, &format!("You are not following {}.", c.name));
        return;
    }
    if !message::ask(
        hwnd,
        &format!(
            "Unfollow {}? Your downloads from this channel will be kept.",
            c.name
        ),
        "&Unfollow",
        "&Keep following",
        false,
    ) {
        say(hwnd, &format!("You are still following {}.", c.name));
        focus(hwnd, IDC_LIST);
        return;
    }
    app.channels.retain(|x| x.id != c.id);
    channels::save(&app.channels);
    refill_channels(hwnd, app);
    let left = count_of(app.channels.len(), "channel", "channels");
    say(
        hwnd,
        &format!("You have unfollowed {}. You now follow {left}.", c.name),
    );
    focus(hwnd, IDC_LIST);
}

/// Shows the channels followed again, if the list is showing them.
fn refill_channels(hwnd: HWND, app: &mut App) {
    let Some(o) = app.online.last_mut() else {
        return;
    };
    if !matches!(o.shows, Shows::Channels) {
        return;
    }
    o.rows = app.channels.iter().cloned().map(Row::Channel).collect();
    // Where the first of those gone was.
    o.at = choose::rows(list(hwnd))
        .first()
        .copied()
        .unwrap_or(0)
        .min(o.rows.len().saturating_sub(1));
    show_top(hwnd, app);
}

// ---------------------------------------------------------------- downloads

/// The YouTube video a download came from.
fn video_of(e: &library::Entry) -> Option<String> {
    library::video_of(Config::past_path().as_deref(), &e.path)
}

fn describe_id(hwnd: HWND, app: &mut App, id: String, name: String) {
    say(hwnd, &format!("Loading the description of {name}."));
    look(hwnd, app, move |stop| {
        let result = youtube::details(&id, stop).map(|d| {
            let mut head = vec![d.channel.clone()];
            if !d.date.is_empty() {
                head.push(d.date.clone());
            }
            if d.seconds > 0 {
                head.push(listen::clock(d.seconds as f64));
            }
            let body = if d.description.trim().is_empty() {
                "This video has no description.".to_string()
            } else {
                d.description
            };
            format!("{}\nBy {}.\n\n{body}", d.title, head.join(", "))
        });
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        Some(Found::Describe { name, result })
    });
}

/// Reads about the video in the Play window `play`.
pub fn read_playing(play: HWND, app: &mut App, what: super::Read, id: String, name: String) {
    match what {
        super::Read::Description => describe_id(play, app, id, name),
        super::Read::Comments => show_comments(play, app, id, name),
        super::Read::Transcript => show_transcript(play, app, id, name),
    }
}

/// Stops what the Play window was looking up, as it has closed.
pub fn stop_play_lookup(app: &mut App) {
    let id = app.play_lookup.take();
    if app.lookup.as_ref().is_some_and(|(n, _)| Some(*n) == id) {
        if let Some((_, stop)) = app.lookup.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// The main window's commands that open the YouTube window, and those of
/// the YouTube menu on a download. False if `id` is none of them.
pub fn download_command(hwnd: HWND, app: &mut App, id: i32) -> bool {
    match id {
        IDM_SEARCH => search(hwnd, app),
        IDM_NEW_VIDEOS => new_videos(hwnd, app),
        IDM_CHANNELS => your_channels(hwnd, app),
        IDM_HISTORY => recently_played(hwnd, app),
        IDM_DESCRIBE | IDM_FOLLOW | IDM_UNFOLLOW | IDM_COPY | IDM_BROWSER | IDM_RELATED
        | IDM_COMMENTS | IDM_TRANSCRIPT => {
            let Some(e) = chosen(hwnd, app) else {
                return true;
            };
            if e.is_playlist() && id != IDM_COPY && id != IDM_BROWSER {
                say(
                    hwnd,
                    "This applies to a single video. Press Enter to open the playlist, then \
                     select a video.",
                );
                return true;
            }
            let known = video_of(&e);
            match (id, known) {
                (
                    IDM_DESCRIBE | IDM_FOLLOW | IDM_UNFOLLOW | IDM_RELATED | IDM_COMMENTS
                    | IDM_TRANSCRIPT,
                    None,
                ) => say(
                    hwnd,
                    &format!("The YouTube address of {} is not known.", e.name),
                ),
                (IDM_DESCRIBE, Some(v)) => describe_id(hwnd, app, v, e.name.clone()),
                (IDM_RELATED, Some(v)) => {
                    let name = e.name.clone();
                    open(hwnd, app, move |b, app| show_related(b, app, v, name));
                }
                (IDM_COMMENTS, Some(v)) => show_comments(hwnd, app, v, e.name.clone()),
                (IDM_TRANSCRIPT, Some(v)) => show_transcript(hwnd, app, v, e.name.clone()),
                (IDM_FOLLOW, Some(v)) => follow_video(hwnd, app, v, &e.name),
                (IDM_UNFOLLOW, Some(v)) => {
                    say(hwnd, &format!("Looking up the channel for {}.", e.name));
                    look(hwnd, app, move |stop| {
                        let r = youtube::details(&v, stop).map(|d| (d.channel_id, d.channel));
                        if stop.load(Ordering::Relaxed) {
                            return None;
                        }
                        Some(Found::Unfollow(r))
                    });
                }
                _ => {
                    let Some(url) = address_of(&e) else {
                        say(
                            hwnd,
                            &format!("The web address of {} is not known.", e.name),
                        );
                        return true;
                    };
                    address(hwnd, &url, &e.name, id == IDM_COPY);
                }
            }
        }
        _ => return false,
    }
    true
}

/// The web address a download came from, if VidFetch knows it.
pub fn address_of(e: &library::Entry) -> Option<String> {
    match &e.kind {
        Kind::Playlist { url, .. } if !url.is_empty() => Some(url.clone()),
        _ => library::source_of(&Config::past_path()?, &e.path),
    }
}

/// Copies the addresses `urls` of the `asked` items chosen, one on each line.
pub fn copy_several(hwnd: HWND, urls: &[String], asked: usize) {
    let said = if urls.is_empty() {
        "No web address is known for the selected items.".to_string()
    } else if !downloads::copy(hwnd, &urls.join("\r\n")) {
        "The clipboard is in use by another program. Please try again.".to_string()
    } else {
        let without = match asked - urls.len() {
            0 => String::new(),
            n => format!(" {n} had no known address."),
        };
        format!(
            "Copied {}, one per line.{without}",
            count_of(urls.len(), "web address", "web addresses")
        )
    };
    say(hwnd, &said);
}

/// Whether a download is known to have come from YouTube, for the menus.
pub fn knows_video(e: &library::Entry) -> bool {
    video_of(e).is_some()
}

/// Copies `url`, or opens it in the browser; says so.
fn address(hwnd: HWND, url: &str, name: &str, copy: bool) {
    if copy {
        if downloads::copy(hwnd, url) {
            say(hwnd, &format!("Copied the web address of {name}."));
        } else {
            say(
                hwnd,
                "The clipboard is in use by another program. Please try again.",
            );
        }
    } else if downloads::browse(url) {
        say(hwnd, &format!("Opening {name} in your browser."));
    } else {
        say(hwnd, "Your browser could not be opened.");
    }
}

// ---------------------------------------------------------------- commands

/// The channel a row is about, or the one whose list is shown.
fn channel_in(app: &App, row: Option<&Row>) -> Option<Channel> {
    match row {
        Some(Row::Channel(c)) | Some(Row::Playlists(c)) => Some(c.clone()),
        Some(Row::Video { v, .. }) if !v.channel_id.is_empty() => {
            Some(Channel::named(&v.channel_id, &v.channel))
        }
        _ => match app.online.last().map(|o| &o.shows) {
            Some(Shows::Channel(c)) | Some(Shows::Playlists(c)) => Some(c.clone()),
            _ => None,
        },
    }
}

fn follows(app: &App, c: &Channel) -> bool {
    app.channels.iter().any(|x| x.id == c.id)
}

/// The web address and name of a row, if it has one.
fn row_address(row: &Row) -> Option<(String, String)> {
    match row {
        Row::Channel(c) | Row::Playlists(c) => Some((c.url(), c.name.clone())),
        Row::Playlist(p) => Some((p.url(), p.title.clone())),
        Row::Played(p) if p.video().is_none() => page_of(p).map(|url| (url, p.name.clone())),
        row => row.about().map(|v| (v.url(), v.title)),
    }
}

/// What acts on every row chosen, when several are; false for anything else,
/// which acts on the one with the focus.
fn on_several(hwnd: HWND, app: &mut App, id: i32) -> bool {
    if !choose::several(list(hwnd)) {
        return false;
    }
    let rows = chosen_rows(hwnd, app);
    match id {
        IDM_OPEN => match rows.iter().position(can_step) {
            Some(at) => play_from(hwnd, app, rows, at, true),
            None => return false,
        },
        IDM_DOWNLOAD => download_several(hwnd, app, &rows),
        IDM_COPY => {
            let urls: Vec<String> = rows
                .iter()
                .filter_map(row_address)
                .map(|(url, _)| url)
                .collect();
            copy_several(hwnd, &urls, rows.len());
        }
        IDM_DELETE | IDM_UNFOLLOW => {
            let followed: Vec<Channel> = rows
                .iter()
                .filter_map(|r| match r {
                    Row::Channel(c) if follows(app, c) => Some(c.clone()),
                    _ => None,
                })
                .collect();
            let played: Vec<String> = rows
                .iter()
                .filter_map(|r| match r {
                    Row::Played(p) => Some(p.key.clone()),
                    _ => None,
                })
                .collect();
            if followed.len() > 1 {
                unfollow_several(hwnd, app, &followed);
            } else if id == IDM_DELETE && !played.is_empty() {
                forget_played(hwnd, app, &played);
            } else {
                return false;
            }
        }
        _ => return false,
    }
    true
}

/// Takes those remembered as `keys` off Recently played.
fn forget_played(hwnd: HWND, app: &mut App, keys: &[String]) {
    let Some(o) = app.online.last_mut() else {
        return;
    };
    let taken = |r: &Row| matches!(r, Row::Played(p) if keys.contains(&p.key));
    let first = o.rows.iter().position(taken).unwrap_or(0);
    let name = match o.rows.get(first) {
        Some(Row::Played(p)) if keys.len() == 1 => p.name.clone(),
        _ => count_of(keys.len(), "item", "items"),
    };
    for key in keys {
        history::remove(key);
    }
    o.rows.retain(|r| !taken(r));
    o.at = first.min(o.rows.len().saturating_sub(1));
    let left = if o.rows.is_empty() {
        "The list is now empty. Press Backspace to go back.".to_string()
    } else {
        format!("{} left.", count_of(o.rows.len(), "item", "items"))
    };
    show_top(hwnd, app);
    say(
        hwnd,
        &format!("Removed {name} from the list. No files were deleted. {left}"),
    );
}

/// A command in the YouTube window. False for what it does not know.
fn command(hwnd: HWND, app: &mut App, id: i32) -> bool {
    if super::is_option(id) {
        // The main window keeps the options; what it says is said here.
        let main = main_of(hwnd, app);
        HUSH.with(|h| h.set(true));
        super::command(main, app, id);
        HUSH.with(|h| h.set(false));
        say(hwnd, &get_text(main, IDC_STATUS));
        return true;
    }
    if super::is_shared(id) {
        super::command(hwnd, app, id);
        if let Some(app) = unsafe { super::app(hwnd) } {
            refresh_home(app);
        }
        return true;
    }
    if on_several(hwnd, app, id) {
        return true;
    }
    let row = chosen_row(hwnd, app);
    let r = row.as_ref().map(|(_, r)| r);
    match id {
        IDM_CHOOSE_ALL => {
            focus(hwnd, IDC_LIST);
            choose::all(list(hwnd));
        }
        IDM_SEARCH => search(hwnd, app),
        IDM_NEW_VIDEOS => new_videos(hwnd, app),
        IDM_CHANNELS => your_channels(hwnd, app),
        IDM_HISTORY => recently_played(hwnd, app),
        IDM_BACK => back(hwnd, app),
        IDM_HOME => go_home(hwnd, app),
        IDM_CLOSE => close(hwnd, app),
        IDM_HELP => help(hwnd),
        IDM_RELATED => match r.and_then(Row::about) {
            Some(v) => show_related(hwnd, app, v.id, v.title),
            None => say(hwnd, "Please select a video first."),
        },
        IDM_COMMENTS => match r.and_then(Row::about) {
            Some(v) => show_comments(hwnd, app, v.id, v.title),
            None => say(hwnd, "Please select a video first."),
        },
        IDM_TRANSCRIPT => match r.and_then(Row::about) {
            Some(v) => show_transcript(hwnd, app, v.id, v.title),
            None => say(hwnd, "Please select a video first."),
        },
        IDM_SEARCH_CHANNEL => match channel_in(app, r) {
            Some(c) => search_channel(hwnd, app, c),
            None => say(hwnd, "Please select a channel or a video first."),
        },
        IDM_OPEN => match row {
            Some((_, Row::Video { v, .. })) if is_live(&v) => say(hwnd, LIVE),
            Some((i, Row::Video { .. } | Row::Played(_))) => play_row(hwnd, app, i),
            Some((_, Row::Channel(c))) => show_channel(hwnd, app, c),
            Some((_, Row::Playlists(c))) => show_playlists(hwnd, app, c),
            Some((_, Row::Playlist(p))) => show_playlist(hwnd, app, p),
            Some((_, Row::More(t))) => more(hwnd, app, t),
            Some((_, Row::Home(place, _))) => go_to(hwnd, app, place),
            None => say(hwnd, "The list is empty. Press Backspace to go back."),
        },
        IDM_DOWNLOAD => match row {
            Some((_, Row::Channel(c))) | Some((_, Row::Playlists(c))) => download_all(
                hwnd,
                app,
                c.videos_url(),
                &format!(
                    "Download every video by {} into a separate folder? A channel can contain \
                     hundreds of videos. Later, press Ctrl+U in your downloads to add only the \
                     new ones.",
                    c.name
                ),
            ),
            Some((_, Row::Playlist(p))) => download_all(
                hwnd,
                app,
                p.url(),
                &format!(
                    "Download the whole playlist {}{} into a separate folder? Later, press Ctrl+U \
                     in your downloads to add only the new videos.",
                    p.title,
                    if p.count.is_empty() {
                        String::new()
                    } else {
                        format!(", {}", p.count)
                    }
                ),
            ),
            Some((_, Row::Video { v, .. })) if is_live(&v) => say(hwnd, LIVE),
            Some((_, row)) => match row.video() {
                Some(v) => {
                    let said = download_video(hwnd, &v);
                    say(hwnd, &said);
                    focus(hwnd, IDC_LIST);
                }
                None => say(hwnd, "This is already downloaded."),
            },
            None => say(hwnd, "Please select a video first."),
        },
        IDM_DESCRIBE => match r.and_then(Row::about) {
            Some(v) if !v.description.trim().is_empty() => {
                message::description(
                    hwnd,
                    &format!(
                        "{}\nBy {}, {}.\n\n{}",
                        v.title, v.channel, v.when, v.description
                    ),
                );
                focus(hwnd, IDC_LIST);
            }
            Some(v) => describe_id(hwnd, app, v.id.clone(), v.title.clone()),
            None => say(hwnd, "Please select a video first."),
        },
        IDM_CHANNEL => match (channel_in(app, r), r.and_then(Row::about)) {
            (Some(c), _) => show_channel(hwnd, app, c),
            // Related videos do not say their channel's id.
            (None, Some(v)) => {
                say(hwnd, "Looking up the channel.");
                look(hwnd, app, move |stop| {
                    let r = youtube::details(&v.id, stop).map(|d| (d.channel_id, d.channel));
                    if stop.load(Ordering::Relaxed) {
                        return None;
                    }
                    Some(Found::OpenChannel(r))
                });
            }
            (None, None) => say(hwnd, "The channel for this item is not known."),
        },
        IDM_PLAYLISTS => match channel_in(app, r) {
            Some(c) => show_playlists(hwnd, app, c),
            None => say(hwnd, "The channel for this item is not known."),
        },
        IDM_FOLLOW => match (r, channel_in(app, r)) {
            (_, Some(c)) => follow(hwnd, app, c.id, c.name),
            (Some(row), None) => match row.about() {
                Some(v) => follow_video(hwnd, app, v.id.clone(), &v.title),
                None => say(hwnd, "Please select a video first."),
            },
            (None, None) => say(hwnd, "Please select a video first."),
        },
        IDM_DELETE if matches!(r, Some(Row::Played(_))) => {
            if let Some((_, Row::Played(p))) = row {
                forget_played(hwnd, app, &[p.key]);
            }
        }
        IDM_UNFOLLOW | IDM_DELETE => match channel_in(app, r) {
            Some(c) if id == IDM_UNFOLLOW || matches!(r, Some(Row::Channel(_))) => {
                unfollow(hwnd, app, &c)
            }
            _ if id == IDM_DELETE => say(
                hwnd,
                "Delete removes items from Recently played, or unfollows a channel in Your \
                 channels. To delete a download, go to the main window.",
            ),
            _ => say(hwnd, "Please select a channel or a video first."),
        },
        IDM_COPY | IDM_BROWSER => match r.and_then(row_address) {
            Some((url, name)) => address(hwnd, &url, &name, id == IDM_COPY),
            None if !matches!(r, Some(Row::Played(_))) => say(hwnd, "Please select a video first."),
            None => say(
                hwnd,
                "That is a download, with no web address VidFetch knows.",
            ),
        },
        _ => return false,
    }
    true
}

/// Greys out what cannot apply to the row chosen, as the user asked
/// (milestone 4 test, section 1); the buttons stay as they are.
fn init_menu(hwnd: HWND, app: &App, menu: HMENU) {
    super::fill_options(
        super::submenu(unsafe { GetMenu(hwnd) }, OPTIONS_MENU),
        &app.cfg,
        menu,
    );
    super::fill_playing(menu);
    let row = chosen_row(hwnd, app).map(|(_, r)| r);
    let r = row.as_ref();
    let video = r.and_then(Row::about);
    let channel = channel_in(app, r);
    let followed = channel.as_ref().is_some_and(|c| follows(app, c));
    let whole = matches!(
        r,
        Some(Row::Channel(_) | Row::Playlists(_) | Row::Playlist(_))
    );
    let enable = |id: i32, on: bool| unsafe {
        let _ = EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED },
        );
    };
    enable(IDM_UPDATE_YTDLP, app.job.is_none());
    enable(IDM_DENO, app.job.is_none());
    enable(IDM_BACKUP, !app.channels.is_empty());
    enable(IDM_OPEN, r.is_some());
    enable(IDM_DOWNLOAD, r.and_then(Row::video).is_some() || whole);
    enable(IDM_DESCRIBE, video.is_some());
    enable(
        IDM_CHANNEL,
        (channel.is_some() || video.is_some())
            && !matches!(app.online.last().map(|o| &o.shows), Some(Shows::Channel(_))),
    );
    enable(IDM_RELATED, video.is_some());
    enable(IDM_COMMENTS, video.is_some());
    enable(IDM_TRANSCRIPT, video.is_some());
    enable(IDM_SEARCH_CHANNEL, channel.is_some());
    enable(IDM_PLAYLISTS, channel.is_some());
    enable(
        IDM_FOLLOW,
        (channel.is_some() && !followed) || (channel.is_none() && video.is_some()),
    );
    enable(IDM_UNFOLLOW, followed);
    enable(IDM_COPY, video.is_some() || whole);
    enable(IDM_BROWSER, video.is_some() || whole);
    enable(
        IDM_DELETE,
        matches!(r, Some(Row::Played(_) | Row::Channel(_))),
    );
    enable(IDM_BACK, app.online.len() > 1);
    enable(IDM_CHOOSE_ALL, r.is_some());
    if choose::several(list(hwnd)) {
        let rows = chosen_rows(hwnd, app);
        let any = rows.iter().any(|r| row_address(r).is_some());
        enable(IDM_DOWNLOAD, any);
        enable(IDM_COPY, any);
    }
}

/// The context menu for the row chosen, or for all of those chosen.
fn context_menu(hwnd: HWND, app: &mut App, at: LPARAM) {
    let lb = list(hwnd);
    let mouse = at_mouse(at);
    if let Some((x, y)) = mouse {
        choose::under(lb, x, y);
    }
    let rows = chosen_rows(hwnd, app);
    let mut items = match rows.as_slice() {
        [] => vec![
            (IDM_SEARCH, "&Search YouTube...\tCtrl+F"),
            (IDM_HOME, "YouTube &home\tCtrl+Y"),
        ],
        [row] => {
            let shown = matches!(app.online.last().map(|o| &o.shows), Some(Shows::Channel(_)));
            let channel = channel_in(app, Some(row));
            let followed = channel.as_ref().is_some_and(|c| follows(app, c));
            menu_for(row, shown, channel.is_some(), followed)
        }
        rows => several_menu(rows),
    };
    if app.online.len() > 1 {
        items.extend([(0, ""), BACK]);
    }
    if let Some(id) = downloads::context_menu(hwnd, lb, mouse, &items) {
        command(hwnd, app, id);
    }
}

const BACK: (i32, &str) = (IDM_BACK, "Bac&k\tBackspace");

/// With several rows chosen: what can be done to them all.
fn several_menu(rows: &[Row]) -> Items {
    let mut items = Vec::new();
    if rows.iter().any(can_step) {
        items.push((IDM_OPEN, "&Play them, one after another\tEnter"));
    }
    if rows.iter().any(|r| row_address(r).is_some()) {
        items.extend([
            (IDM_DOWNLOAD, "&Download them\tCtrl+D"),
            (IDM_COPY, "Cop&y their web addresses\tCtrl+C"),
        ]);
    }
    if rows.iter().all(|r| matches!(r, Row::Played(_))) {
        items.push((IDM_DELETE, "&Remove them from the list\tDelete"));
    }
    if rows.iter().all(|r| matches!(r, Row::Channel(_))) {
        items.push((IDM_UNFOLLOW, "&Unfollow them...\tDelete"));
    }
    items.push(CHOOSE_ALL);
    items
}

/// What can be done to `row`; `shown`: in its own channel's list; `channel`:
/// whether its channel is known, and `followed`.
fn menu_for(row: &Row, shown: bool, channel: bool, followed: bool) -> Items {
    let follow = if followed {
        (IDM_UNFOLLOW, "&Unfollow channel...")
    } else {
        (IDM_FOLLOW, "&Follow channel")
    };
    let web = [
        (IDM_COPY, "Cop&y web address\tCtrl+C"),
        (IDM_BROWSER, "Open in &browser\tCtrl+O"),
    ];
    let video = |play| {
        let mut items = vec![
            (IDM_OPEN, play),
            (IDM_DOWNLOAD, "&Download\tCtrl+D"),
            (IDM_DESCRIBE, "Show d&escription\tCtrl+I"),
            (IDM_RELATED, "Related &videos\tCtrl+R"),
            (IDM_COMMENTS, "Co&mments\tCtrl+K"),
            (IDM_TRANSCRIPT, "&Transcript\tCtrl+T"),
        ];
        if !shown {
            items.push((IDM_CHANNEL, "Show &channel"));
        }
        if channel {
            items.push((IDM_PLAYLISTS, "Show channel's p&laylists"));
            items.push((IDM_SEARCH_CHANNEL, "Search t&his channel...\tCtrl+Shift+F"));
        }
        items.push(follow);
        items.extend(web);
        items
    };
    let mut items = match row {
        Row::Video { .. } => video("&Play\tEnter"),
        Row::Channel(_) => vec![
            (IDM_OPEN, "&Open channel\tEnter"),
            (IDM_PLAYLISTS, "Show p&laylists"),
            (IDM_SEARCH_CHANNEL, "Search t&his channel...\tCtrl+Shift+F"),
            (IDM_DOWNLOAD, "&Download all its videos...\tCtrl+D"),
            web[0],
            web[1],
            if followed {
                (IDM_UNFOLLOW, "&Unfollow channel...\tDelete")
            } else {
                follow
            },
        ],
        Row::Playlists(_) => vec![
            (IDM_OPEN, "Show p&laylists\tEnter"),
            (
                IDM_DOWNLOAD,
                "&Download all the channel's videos...\tCtrl+D",
            ),
            (IDM_COPY, "Cop&y the channel's web address\tCtrl+C"),
            (IDM_BROWSER, "Open the channel in the &browser\tCtrl+O"),
        ],
        Row::Playlist(_) => vec![
            (IDM_OPEN, "&Open playlist\tEnter"),
            (IDM_DOWNLOAD, "&Download whole playlist...\tCtrl+D"),
            web[0],
            web[1],
        ],
        Row::More(_) => vec![(IDM_OPEN, "Load &more\tEnter")],
        Row::Home(..) => return vec![(IDM_OPEN, "&Open\tEnter")],
        Row::Played(p) => {
            let mut items = if row.about().is_some() {
                video("&Resume playing\tEnter")
            } else {
                vec![(IDM_OPEN, "&Resume playing\tEnter")]
            };
            // Downloaded already.
            if p.video().is_none() {
                items.retain(|i| i.0 != IDM_DOWNLOAD);
            }
            items.push((IDM_DELETE, "Remove from l&ist\tDelete"));
            items
        }
    };
    items.extend([(0, ""), CHOOSE_ALL]);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_an_ampersand_make_no_mnemonic() {
        let o = Online {
            shows: Shows::Search(Query {
                text: "M&S".into(),
                ..Query::default()
            }),
            rows: Vec::new(),
            at: 0,
            loading: false,
        };
        assert_eq!(label(&o), "Results sho&wn for M&&S:");
        assert_eq!(spoken(&label(&o)), "Results shown for M&S");
        assert_eq!(title(&o), "YouTube results for M&S - VidFetch");
    }

    #[test]
    fn a_playlists_count_is_read() {
        assert_eq!(count_in("95 videos"), Some(95));
        assert_eq!(count_in("1,204 videos"), Some(1204));
        assert_eq!(count_in(""), None);
    }

    #[test]
    fn the_enter_button_says_what_enter_does() {
        assert_eq!(enter_words(None), "&Play  Enter");
        assert_eq!(
            enter_words(Some(&Row::More("x".into()))),
            "Load &more  Enter"
        );
    }

    #[test]
    fn context_menu_letters_are_unique() {
        let channel = Channel::named("UC1", "One");
        let played = |key: &str| {
            Row::Played(Played {
                key: key.into(),
                name: String::new(),
                when: 0,
                page: String::new(),
            })
        };
        let rows = [
            Row::Video {
                v: Video::default(),
                new: false,
            },
            Row::Channel(channel.clone()),
            Row::Playlists(channel),
            Row::Playlist(Playlist::default()),
            Row::More(String::new()),
            played(&places::of_video("abcdefghijk")),
            played("C:\\a.m4a"),
        ];
        for row in &rows {
            for followed in [false, true] {
                let mut items = menu_for(row, false, true, followed);
                items.push(BACK);
                crate::ui::tests::unique_letters(&items);
            }
            let mut items = several_menu(&[row.clone(), row.clone()]);
            items.push(BACK);
            crate::ui::tests::unique_letters(&items);
        }
    }
}
