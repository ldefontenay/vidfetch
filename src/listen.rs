//! The Play window, opened by Enter on a download (asked for in the
//! milestone 2 test, 2.4), or on a video found online, which plays straight
//! from YouTube: its sound, with Play or pause, Back and Forward 10 seconds,
//! and the arrow keys for 2 seconds. Video Scribe's listen.rs (MIT, same
//! author), whose user asked for it here. A video's picture is not shown;
//! Open in the default player, in the list's context menu, does that.
//!
//! Every move is said out loud, as the window has nothing to see: where
//! playing is now, and whether it plays. Except a skip while playing: the
//! sound says where it is, and a time over it is clutter (Video Scribe's
//! round 2 and 3 tests); T says it on request. The Where playing is box
//! holds the same, for reading at any time, and is kept current even while
//! it has focus (milestone 4 test, 2.1).
//!
//! Added for VidFetch (log entry 3, ideas 1 to 4): it carries on where the
//! user stopped last time; Up and Down set the volume, Shift with them the
//! speed; Page Down and Page Up go to the next or previous in the list, as
//! does the end of one when the user asked for that. A YouTube video's
//! chapters, fetched as it starts, are Ctrl with Page Down and Page Up.
//!
//! The window stays open from one to the next, so only the next one's name
//! is said (milestone 4 test, 2.5), and a video online plays as soon as
//! yt-dlp has its address, with "Please wait" until then (3.3).
//!
//! From BlisStudio's listen.rs (same author), for log entry 20: what plays
//! can be left playing (F6). The window is hidden, not closed, and its timer
//! goes on, so everything here works as before, with VidFetch's other windows
//! free. The function keys then reach it from any window of VidFetch's
//! (`Do`), and nothing is said unless asked. The keyboard's own play keys
//! reach it from any program (mediakeys.rs).
//!
//! The window belongs to the main window, and covers whichever window the
//! user was in, that one or the YouTube window, which may close while the
//! sound plays on.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, IsWindowEnabled, VK_CONTROL, VK_DOWN, VK_END, VK_HOME, VK_LEFT,
    VK_MENU, VK_NEXT, VK_PRIOR, VK_RIGHT, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::chapters::{self, Chapter};
use crate::player::{Player, NO_SOUND, SPEED_STEP};
use crate::ui::{self, focus, set_text, Read};
use crate::{places, wide};

const IDD_PLAY: u16 = 110;
const IDC_L_WHERE: i32 = 1060;
const IDC_L_PLAY: i32 = 1061;
const IDC_L_BACK: i32 = 1062;
const IDC_L_FORWARD: i32 = 1063;
const IDC_L_KEYS: i32 = 1064;
const IDC_L_LEAVE: i32 = 1065;

/// What the keys do, in a box to read, not said as the window opens.
const KEYS: &str = "Left and Right arrows: move 2 seconds back or forward.\r\n\
                    Home: start of video. End: move to 10 seconds before the end.\r\n\
                    T: time elapsed.\r\n\
                    Up and Down arrows: adjust volume.\r\n\
                    Shift with Up and Down arrows: adjust speed.\r\n\
                    Page Down and Page Up: skip to next or previous video in the list.\r\n\
                    Ctrl Page Down and Page Up: jump to next or previous chapter.\r\n\
                    Ctrl+D: download video, when listening online.\r\n\
                    Ctrl+I: description. Ctrl+K: comments. Ctrl+T: transcript.\r\n\
                    Shift+F10, or the Applications key: all of these in a menu.\r\n\
                    Tab out of this help box to make sure these keys work reliably.\r\n\
                    F6: leave it playing, and go back to the list. F6 there comes back here.\r\n\
                    These work here and in the rest of VidFetch: F7: pause/resume. F8: what is playing. F9 and Shift+F9: next or previous. F11 and F12: quieter or louder. Shift+F7: stop.\r\n\
                    Escape: stop, and close player.";

/// Posted to the main window when the Play window is over, or left with its
/// sound playing: LPARAM is a boxed `Over`.
pub const WM_PLAY_OVER: u32 = WM_APP + 40;
/// Posted to the Play window by itself: it is closed, and goes once nothing
/// is using it.
const WM_GONE: u32 = WM_APP + 41;
/// Posted to the main window when F11 or F12 moved the volume sound is
/// lowered to outside the Play window: WPARAM is the percentage.
pub const WM_PLAY_LEVEL: u32 = WM_APP + 42;

/// How the Play window went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Closed while it was shown.
    Closed,
    /// Left, with the sound playing on.
    Left,
    /// Over while out of sight: stopped, ended or failed.
    Unseen,
}

/// What the main window is told when the Play window goes.
pub struct Over {
    pub how: How,
    pub name: String,
    /// The speed it was left at, kept for next time.
    pub speed: f64,
}

/// What can be asked of the sound from any window of VidFetch's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Leave the Play window with the sound playing, or come back to it.
    Window,
    Pause,
    Stop,
    What,
    Next,
    Previous,
    Quieter,
    Louder,
}

/// The function key that asks it, if `key` is one: the same as BlisStudio's.
pub fn key_for(key: u16, shift: bool) -> Option<Do> {
    Some(match (key, shift) {
        (0x75, false) => Do::Window,
        (0x76, false) => Do::Pause,
        (0x76, true) => Do::Stop,
        (0x77, false) => Do::What,
        (0x78, false) => Do::Next,
        (0x78, true) => Do::Previous,
        (0x7A, false) => Do::Quieter,
        (0x7B, false) => Do::Louder,
        _ => return None,
    })
}

/// How many in a row may fail out of sight before playing stops: without the
/// internet, the whole list would.
const FAILURES: u32 = 3;

/// The timer that quietens the window's opening, how often, and how many times.
const HUSH_TIMER: usize = 77;
const HUSH_MS: u32 = 220;
const HUSHES: u32 = 4;

/// Seconds a button skips, and an arrow key.
const SKIP: f64 = 10.0;
const STEP: f64 = 2.0;
/// Percent of volume an arrow key moves (milestone 4 test, 2.2: "increments
/// of 5%").
const LOUDER: i32 = 5;
/// The key that says where playing is, and the one that downloads.
const VK_T: u16 = b'T' as u16;
const VK_D: u16 = b'D' as u16;
const VK_I: u16 = b'I' as u16;
const VK_K: u16 = b'K' as u16;

/// How often the window checks on the player: for the end, for a sound
/// that has come, and to keep the Where playing is box current.
const TICK_MS: u32 = 250;
const TIMER: usize = 1;

/// Where the sound is.
pub enum Source {
    /// A file, or a web address.
    Ready(String),
    /// Being found on a thread: its address, or why not, when it comes.
    Coming(Receiver<Result<String, String>>),
}

/// Finds a sound's address again.
pub type Again = Box<dyn FnMut() -> Receiver<Result<String, String>>>;

/// One thing to play.
pub struct Track {
    pub source: Source,
    /// What is playing, for the title.
    pub name: String,
    /// Where it is remembered (places.rs).
    pub key: String,
    /// The YouTube video it is, if known, for its chapters.
    pub video: Option<String>,
    /// Its web page, if it is online, to fetch its sound whole if need be.
    pub page: Option<String>,
    /// The file it is, if it is one of the downloads.
    pub file: Option<PathBuf>,
    /// Finds its address again, once yt-dlp has been fetched for it.
    pub again: Option<Again>,
    pub has_next: bool,
    pub has_previous: bool,
    /// Ctrl+D: downloads it, if it is online; what to say.
    pub download: Option<Box<dyn FnMut() -> String>>,
}

/// What to play, and what the window may do besides.
pub type Step = Box<dyn FnMut(bool) -> Option<Track>>;

pub struct Listen {
    pub track: Track,
    /// Playing speed, kept from one to the next.
    pub speed: f64,
    /// At the end, go on to the next.
    pub play_next: bool,
    /// Every silence cut to a second.
    pub cut_silence: bool,
    /// Page Down (true) and Page Up: the next or previous in the list, which
    /// the list chooses as it goes.
    pub step: Option<Step>,
}

/// A video's chapters: None while they are being fetched.
type Chapters = Arc<Mutex<Option<Vec<Chapter>>>>;

struct State {
    /// None until the sound has come.
    player: Option<Player>,
    listen: Listen,
    main: HWND,
    /// The window it is shown over, which cannot be used meanwhile.
    cover: HWND,
    /// Shown again after being left: what is playing is said once it is up.
    back: bool,
    /// How many have failed in a row out of sight.
    failures: u32,
    /// What the Where playing is box last said, to change it only when needed.
    shown: String,
    chapters: Chapters,
    /// Say the name as it starts: it came by Page Down, or at the end of
    /// the one before.
    stepped: bool,
    /// How many times the opening has been quietened.
    hushed: u32,
    /// The file played instead, after a source gave no sound.
    whole: bool,
}

thread_local! {
    /// The window, shown or left playing, for the keyboard hook.
    static OPEN: Cell<Option<HWND>> = const { Cell::new(None) };
    /// Whether it is shown.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    static HOOKED: Cell<bool> = const { Cell::new(false) };
    /// At the end of one, go on to the next.
    static PLAY_NEXT: Cell<bool> = const { Cell::new(false) };
    /// A play key was pressed in another program: nothing is said.
    static QUIET: Cell<bool> = const { Cell::new(false) };
    /// What sound is lowered to outside the Play window, in percent, if it is.
    static LEVEL: Cell<Option<u32>> = const { Cell::new(None) };
    /// The list still follows what plays: until the window is left, when the
    /// list is the user's.
    static FOLLOWS: Cell<bool> = const { Cell::new(false) };
}

fn open_window() -> Option<HWND> {
    OPEN.with(|o| o.get())
}

/// Something plays or is paused: in the Play window, or left playing.
pub fn is_open() -> bool {
    open_window().is_some()
}

/// The Play window, while it is shown.
pub fn window() -> Option<HWND> {
    open_window().filter(|_| SHOWN.with(|s| s.get()))
}

/// Whether the list the sound came from is to follow it.
pub fn follows() -> bool {
    FOLLOWS.with(|f| f.get())
}

/// Whether what plays is remembered under `key`.
pub fn playing_now(key: &str) -> bool {
    open_window().is_some_and(|h| unsafe { state(h) }.listen.track.key == key)
}

/// The name of what plays, if it is the file `path`, or is in the folder
/// `path`: it is in use, and must stay where it is.
pub fn playing_from(path: &Path) -> Option<String> {
    let track = &unsafe { state(open_window()?) }.listen.track;
    track
        .file
        .as_ref()
        .filter(|f| f.starts_with(path))
        .map(|_| track.name.clone())
}

/// Opens the window and plays, from where the user stopped last time if they
/// did, and on through the list as the user goes. Returns at once; the window
/// it covers cannot be used until it is closed or left, and `main` is then
/// sent WM_PLAY_OVER. What played before stops.
pub fn show(main: HWND, listen: Listen) {
    stop();
    play_next(listen.play_next);
    let cover = ui::behind(main);
    let state = Box::new(State {
        // Opened in the window, once it is there to say why one fails.
        player: None,
        chapters: chapters_of(listen.track.video.clone()),
        listen,
        main,
        cover,
        back: false,
        failures: 0,
        shown: String::new(),
        stepped: false,
        hushed: 0,
        whole: false,
    });
    unsafe {
        if !HOOKED.with(|h| h.replace(true)) {
            // For as long as VidFetch runs; Windows takes it away.
            let _ = SetWindowsHookExW(WH_MSGFILTER, Some(keys), None, GetCurrentThreadId());
        }
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        let _ = EnableWindow(cover, false);
        SHOWN.with(|s| s.set(true));
        FOLLOWS.with(|f| f.set(true));
        // The window owns its state from WM_INITDIALOG on, and lets it go
        // in WM_NCDESTROY.
        match CreateDialogParamW(
            Some(instance.into()),
            PCWSTR(IDD_PLAY as usize as *const u16),
            Some(main),
            Some(proc),
            LPARAM(Box::into_raw(state) as isize),
        ) {
            Ok(hwnd) => {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            Err(_) => {
                SHOWN.with(|s| s.set(false));
                let _ = EnableWindow(cover, true);
            }
        }
    }
}

/// The sound stops and the window goes, if there is one; the speed it was
/// left at.
pub fn stop() -> Option<f64> {
    let hwnd = open_window()?;
    let s = unsafe { state(hwnd) };
    close(hwnd, s);
    Some(s.listen.speed)
}

/// For the windows' message loops: whether the message was the Play
/// window's, or one of its keys, and has been dealt with.
pub fn dialog_message(msg: &MSG) -> bool {
    if window().is_some_and(|hwnd| unsafe { IsDialogMessageW(hwnd, msg) }.as_bool()) {
        return true;
    }
    // With something playing, the hook has these; with nothing, that is said.
    let down = |k: u16| unsafe { GetKeyState(k as i32) } < 0;
    if msg.message == WM_KEYDOWN
        && !is_open()
        && !down(VK_CONTROL.0)
        && key_for(msg.wParam.0 as u16, down(VK_SHIFT.0)).is_some()
    {
        if !held(msg) {
            nothing(unsafe { GetAncestor(msg.hwnd, GA_ROOT) });
        }
        return true;
    }
    false
}

/// Says, from `hwnd`, that nothing is playing.
pub fn nothing(hwnd: HWND) {
    ui::say(
        hwnd,
        "Nothing is playing. Enter on a download or a video plays it.",
    );
}

/// Does what was asked of the sound, from the menus or a function key.
/// False if nothing plays.
pub fn ask(what: Do) -> bool {
    let Some(hwnd) = open_window() else {
        return false;
    };
    let s = unsafe { state(hwnd) };
    // A window of its own is open, such as the comments: it comes first.
    if asking(hwnd) && matches!(what, Do::Window | Do::Stop) {
        say(hwnd, "Close this window first.");
        return true;
    }
    match what {
        Do::Window if window().is_some() => leave(hwnd, s),
        Do::Window => come_back(hwnd, s),
        Do::Pause => toggle(hwnd, s),
        Do::Stop => {
            let main = s.main;
            let text = format!("Stopped {}.", s.listen.track.name);
            close(hwnd, s);
            tell(main, &text);
        }
        Do::What => {
            let text = what_plays(s);
            say(hwnd, &text);
        }
        Do::Next => go(hwnd, s, true, true),
        Do::Previous => go(hwnd, s, false, true),
        Do::Quieter => louder(hwnd, s, -LOUDER),
        Do::Louder => louder(hwnd, s, LOUDER),
    }
    true
}

/// One of the keyboard's or a headset's own play keys (`mediakeys`), which
/// work whatever program is in front. In VidFetch they say what F7 to F9 say;
/// elsewhere nothing is said, as the sound is the answer.
pub fn media(key: usize) {
    use crate::mediakeys as keys;
    let Some(hwnd) = open_window() else {
        return;
    };
    let here = ui::ours_in_front();
    let playing = unsafe { state(hwnd) }
        .player
        .as_ref()
        .is_none_or(|p| p.playing());
    let what = match key {
        // Windows says which it wants; doing the other would be worse than
        // doing nothing.
        keys::PLAY if !playing => Do::Pause,
        keys::PAUSE if playing => Do::Pause,
        // Closing the Play window would bring VidFetch to the front.
        keys::STOP if !here && window().is_some() && playing => Do::Pause,
        keys::STOP if here || window().is_none() => Do::Stop,
        keys::NEXT => Do::Next,
        keys::PREVIOUS => Do::Previous,
        _ => return,
    };
    QUIET.with(|q| q.set(!here));
    ask(what);
    QUIET.with(|q| q.set(false));
    tell_keys();
}

/// Windows is told what is playing, for those keys.
fn tell_keys() {
    let Some(hwnd) = open_window() else {
        return;
    };
    let s = unsafe { state(hwnd) };
    let playing = s.player.as_ref().is_none_or(|p| p.playing());
    crate::mediakeys::now(s.main, Some((&s.listen.track.name, playing)));
}

/// Whether the Play window has opened a window of its own, over it: the
/// comments, or a question.
fn asking(hwnd: HWND) -> bool {
    window().is_some() && !unsafe { IsWindowEnabled(hwnd) }.as_bool()
}

/// The same, for a copied link that would play in its place.
pub fn is_asking() -> bool {
    window().is_some_and(asking)
}

/// Goes back to what plays out of sight, playing on if it was paused.
pub fn back_to() {
    if let Some(hwnd) = open_window().filter(|_| window().is_none()) {
        if let Some(p) = &unsafe { state(hwnd) }.player {
            if !p.playing() {
                p.play();
            }
        }
        ask(Do::Window);
    }
}

/// At the end of one, go on to the next: as set now, for what plays too.
pub fn play_next(on: bool) {
    PLAY_NEXT.with(|p| p.set(on));
}

/// The options as set now, for what plays too; silences are cut, or not, from
/// the next one on.
pub fn options(speed: f64, cut_silence: bool) {
    if let Some(hwnd) = open_window() {
        let s = unsafe { state(hwnd) };
        s.listen.cut_silence = cut_silence;
        if (s.listen.speed - speed).abs() > 0.001 {
            s.listen.speed = speed;
            if let Some(p) = s.player.as_mut() {
                p.set_speed(speed);
            }
        }
    }
}

/// Sound is lowered to `level` percent outside the Play window, or not at
/// all: as set now, for what plays too.
pub fn lower_to(level: Option<u32>) {
    if LEVEL.with(|l| l.replace(level)) != level {
        settle_ceiling();
    }
}

/// How loud sound may be now: as the user has it in the Play window, and
/// lowered once that is left. The user's own volume stays as it is.
fn settle_ceiling() {
    let left = is_open() && window().is_none();
    let now = LEVEL.with(|l| l.get()).filter(|_| left).unwrap_or(100);
    let was = crate::player::CEILING.swap(now, std::sync::atomic::Ordering::Relaxed);
    if was != now {
        if let Some(p) = open_window().and_then(|h| unsafe { state(h) }.player.as_ref()) {
            p.ceiling_changed();
        }
    }
}

/// "Night walk, 1:23 of 5:11, playing."
fn what_plays(s: &State) -> String {
    match &s.player {
        Some(p) => format!(
            "{}, {}, {}.",
            s.listen.track.name,
            where_text(p.at(), p.secs()),
            how(p)
        ),
        None => waiting(s),
    }
}

/// Tells the main window that the Play window went, and how.
fn over(s: &State, how: How) {
    let over = Box::into_raw(Box::new(Over {
        how,
        name: s.listen.track.name.clone(),
        speed: s.listen.speed,
    }));
    unsafe {
        if PostMessageW(Some(s.main), WM_PLAY_OVER, WPARAM(0), LPARAM(over as isize)).is_err() {
            drop(Box::from_raw(over));
        }
    }
}

/// F6: the window goes out of sight, the sound plays on, and the window it
/// covered is back.
fn leave(hwnd: HWND, s: &mut State) {
    keep_place(s);
    // One that could not be played has nothing to go on with.
    if s.player.is_none() && !matches!(s.listen.track.source, Source::Coming(_)) {
        close(hwnd, s);
        return;
    }
    SHOWN.with(|o| o.set(false));
    FOLLOWS.with(|f| f.set(false));
    settle_ceiling();
    unsafe {
        let _ = KillTimer(Some(hwnd), HUSH_TIMER);
        // The window covered first, or Windows would bring another program's
        // to the front.
        let _ = EnableWindow(s.cover, true);
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = SetForegroundWindow(s.cover);
    }
    over(s, How::Left);
}

/// F6 again: the window is shown as it was left, over the window the user is
/// in now.
fn come_back(hwnd: HWND, s: &mut State) {
    let cover = ui::behind(s.main);
    if !unsafe { IsWindowEnabled(cover) }.as_bool() {
        return say(
            hwnd,
            "Close this window first. F6 then goes back to what is playing.",
        );
    }
    s.cover = cover;
    SHOWN.with(|o| o.set(true));
    settle_ceiling();
    s.hushed = 0;
    s.back = true;
    s.failures = 0;
    unsafe {
        let _ = EnableWindow(cover, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        SetTimer(Some(hwnd), HUSH_TIMER, HUSH_MS, None);
    }
    title(hwnd, s);
    focus(hwnd, IDC_L_PLAY);
    show_where(hwnd, s);
}

/// Remembers where the one playing is, and the speed.
fn keep_place(s: &mut State) {
    if let Some(p) = &s.player {
        let at = if p.finished() { 0.0 } else { p.at() };
        places::set(&s.listen.track.key, at, p.secs());
        s.listen.speed = p.speed();
    }
}

/// Fetches a video's chapters on a thread.
fn chapters_of(video: Option<String>) -> Chapters {
    let chapters: Chapters = Arc::new(Mutex::new(None));
    match video {
        Some(id) => {
            let theirs = chapters.clone();
            std::thread::spawn(move || {
                let stop = std::sync::atomic::AtomicBool::new(false);
                let found = crate::youtube::details(&id, &stop)
                    .map(|d| chapters::from_description(&d.description))
                    .unwrap_or_default();
                *theirs.lock().unwrap() = Some(found);
            });
        }
        None => *chapters.lock().unwrap() = Some(Vec::new()),
    }
    chapters
}

/// Seconds as "1:23" or "1:02:05", whole seconds: tenths are too many to
/// listen to.
pub fn clock(t: f64) -> String {
    let s = t.max(0.0).floor() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// "1:23 of 5:11", or "1:23" when the length is not known.
fn where_text(at: f64, secs: f64) -> String {
    if secs > 0.0 {
        format!("{} of {}", clock(at), clock(secs))
    } else {
        clock(at)
    }
}

/// "normal speed", or "1.25 times as fast".
pub fn speed_words(speed: f64) -> String {
    if (speed - 1.0).abs() < 0.01 {
        "normal speed".into()
    } else if speed < 1.0 {
        format!("{} times, slower", trim(speed))
    } else {
        format!("{} times as fast", trim(speed))
    }
}

fn trim(x: f64) -> String {
    let t = format!("{x:.2}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

unsafe fn state<'a>(hwnd: HWND) -> &'a mut State {
    &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State)
}

/// Said from the Play window; or from the window the user is in, and kept in
/// the Status box, while the Play window is out of sight.
fn say(hwnd: HWND, text: &str) {
    if window().is_some() && !QUIET.with(|q| q.get()) {
        crate::announce::say(hwnd, text);
    } else {
        tell(unsafe { state(hwnd) }.main, text);
    }
}

/// Kept in the Status box, and said unless a play key was pressed in another
/// program.
fn tell(main: HWND, text: &str) {
    if QUIET.with(|q| q.get()) {
        ui::note_behind(main, text);
    } else {
        ui::say_behind(main, text);
    }
}

fn how(p: &Player) -> String {
    let playing = if p.playing() { "playing" } else { "paused" };
    if (p.speed() - 1.0).abs() < 0.01 {
        playing.to_string()
    } else {
        format!("{playing}, {}", speed_words(p.speed()))
    }
}

/// What the Where playing is box says while the sound is still coming.
fn waiting(s: &State) -> String {
    format!(
        "Waiting for the sound of {} from YouTube.",
        s.listen.track.name
    )
}

/// Keeps the Where playing is box current, even while it has focus: a
/// screen reader reads the new text when asked, without being interrupted.
fn show_where(hwnd: HWND, s: &mut State) {
    let text = match &s.player {
        Some(p) => format!("{}, {}", where_text(p.at(), p.secs()), how(p)),
        None => waiting(s),
    };
    if text != s.shown {
        set_text(hwnd, IDC_L_WHERE, &text);
        s.shown = text;
    }
}

/// Starts the player just opened, from where the user stopped before. Nothing
/// is said (milestone 6 test, 2.1: "absolutely nothing announced"), except
/// the name of what Page Down or Page Up moved to.
fn start(hwnd: HWND, s: &mut State) {
    let Some(p) = &s.player else { return };
    let from = places::get(&s.listen.track.key).filter(|&at| p.secs() <= 0.0 || at < p.secs());
    if let Some(at) = from {
        p.seek(at);
    }
    p.play();
    show_where(hwnd, s);
    if s.stepped {
        say(hwnd, &format!("{}.", s.listen.track.name));
    }
}

/// JAWS reads a window as it opens and nothing tells it not to, so what it is
/// reading is stopped, a few times as it may start late; then, if the sound
/// is still being found, "Please wait", the only thing said.
///
/// Opened behind another program, if VidFetch could not take the front, it
/// stays quiet: JAWS is reading that program, not this window.
fn hush_opening(hwnd: HWND, s: &mut State) {
    let in_front = unsafe { GetForegroundWindow() } == hwnd;
    if in_front {
        crate::announce::hush();
    }
    s.hushed += 1;
    if s.hushed >= HUSHES {
        unsafe {
            let _ = KillTimer(Some(hwnd), HUSH_TIMER);
        }
        if std::mem::take(&mut s.back) {
            say(hwnd, &what_plays(s));
        } else if s.player.is_none() && in_front {
            say(hwnd, "Please wait.");
        }
    }
}

fn toggle(hwnd: HWND, s: &mut State) {
    let Some(p) = &s.player else {
        say(hwnd, "Please wait: it has not started yet.");
        return;
    };
    let at = where_text(p.at(), p.secs());
    if p.playing() {
        p.pause();
        say(hwnd, &format!("Paused at {at}."));
    } else {
        p.play();
        say(hwnd, &format!("Playing from {at}."));
    }
    show_where(hwnd, s);
}

/// Moves by `by` seconds. Paused, says the time it moved to; playing,
/// nothing, as the sound says where it is.
fn skip(hwnd: HWND, s: &mut State, by: f64) {
    let Some(p) = &s.player else {
        say(hwnd, "Please wait: it has not started yet.");
        return;
    };
    let to = p.seek(p.at() + by);
    if !p.playing() {
        say(hwnd, &clock(to));
    }
    show_where(hwnd, s);
}

/// The chapter playing, as said: "chapter 2 of 5, The plan".
fn chapter_words(s: &State) -> Option<String> {
    let all = s.chapters.lock().unwrap();
    let list = all.as_ref()?;
    let i = chapters::at(list, s.player.as_ref()?.at())?;
    Some(format!(
        "chapter {} of {}, {}",
        i + 1,
        list.len(),
        list[i].name
    ))
}

/// Goes to the next chapter, or back to the start of this one or the one
/// before, as players do: back within 3 seconds of a chapter's start goes to
/// the one before.
fn chapter(hwnd: HWND, s: &mut State, next: bool) {
    let Some(now) = s.player.as_ref().map(|p| p.at()) else {
        say(hwnd, "Please wait: it has not started yet.");
        return;
    };
    let list = s.chapters.lock().unwrap().clone();
    let Some(list) = list else {
        say(
            hwnd,
            "The chapters are still being fetched. Try again in a moment.",
        );
        return;
    };
    if list.is_empty() {
        say(
            hwnd,
            if s.listen.track.video.is_some() {
                "This video has no chapters."
            } else {
                "VidFetch does not know which YouTube video this is, so it has no chapters."
            },
        );
        return;
    }
    let i = chapters::at(&list, now).unwrap_or(0);
    let to = if next {
        if i + 1 >= list.len() {
            say(hwnd, "This is the last chapter.");
            return;
        }
        i + 1
    } else if now - list[i].at < 3.0 {
        i.saturating_sub(1)
    } else {
        i
    };
    if let Some(p) = &s.player {
        p.seek(list[to].at);
    }
    say(
        hwnd,
        &format!(
            "Chapter {} of {}, {}, at {}.",
            to + 1,
            list.len(),
            list[to].name,
            clock(list[to].at)
        ),
    );
    show_where(hwnd, s);
}

/// Goes on to the next or the previous in the list, if there is one, in this
/// same window. `asked`: by the user, who is told its name; when one left
/// playing ends, the next just starts.
fn go(hwnd: HWND, s: &mut State, next: bool, asked: bool) {
    let there = if next {
        s.listen.track.has_next
    } else {
        s.listen.track.has_previous
    };
    let found = if there {
        s.listen.step.as_mut().and_then(|step| step(next))
    } else {
        None
    };
    let Some(track) = found else {
        say(
            hwnd,
            if next {
                "This is the last one in the list."
            } else {
                "This is the first one in the list."
            },
        );
        return;
    };
    keep_place(s);
    // Stopped at once: the old sound must not run on under the new name.
    s.player = None;
    s.listen.track = track;
    s.chapters = chapters_of(s.listen.track.video.clone());
    s.stepped = asked;
    s.whole = false;
    title(hwnd, s);
    open_ready(hwnd, s);
}

/// The window's title: what is playing.
fn title(hwnd: HWND, s: &State) {
    let t = wide(&format!("Playing {} - VidFetch", s.listen.track.name));
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
    }
}

/// Opens the player when the sound is ready; when it is still coming, says
/// the name, and the timer opens it once it comes.
fn open_ready(hwnd: HWND, s: &mut State) {
    let source = match &s.listen.track.source {
        Source::Ready(src) => src.clone(),
        Source::Coming(_) => {
            if s.stepped {
                say(hwnd, &format!("{}.", s.listen.track.name));
                // Said once: when it comes, only where it carries on from.
                s.stepped = false;
            }
            show_where(hwnd, s);
            return;
        }
    };
    match Player::open(&source, s.listen.speed, s.listen.cut_silence) {
        Ok(p) => {
            s.player = Some(p);
            start(hwnd, s);
            s.stepped = false;
        }
        Err(why) => failed(hwnd, s, &why),
    }
}

/// Says why the one chosen cannot play, and shows it in the Where playing
/// is box to read again.
fn failed(hwnd: HWND, s: &mut State, why: &str) {
    s.player = None;
    if why == ui::NEEDS_YTDLP
        && window().is_some()
        && !asking(hwnd)
        && s.listen.track.again.is_some()
    {
        // Nothing of the state is held while the question is up.
        let key = s.listen.track.key.clone();
        s.listen.track.source = Source::Ready(String::new());
        let yes = ui::may_use_ytdlp(hwnd);
        if open_window() != Some(hwnd) {
            return;
        }
        let s = unsafe { state(hwnd) };
        if yes && s.listen.track.key == key {
            if let Some(again) = s.listen.track.again.as_mut() {
                s.listen.track.source = Source::Coming(again());
                say(hwnd, "Fetching yt-dlp. Please wait.");
                show_where(hwnd, s);
                return;
            }
        }
    }
    let text = format!("{} could not be played: {why}", s.listen.track.name);
    if window().is_none() {
        // Left playing: that must be said, as nothing else would show it.
        s.failures += 1;
        if PLAY_NEXT.with(|p| p.get()) && s.listen.track.has_next && s.failures < FAILURES {
            say(hwnd, &format!("{text} Going on to the next one."));
            go(hwnd, s, true, false);
            return;
        }
        let main = s.main;
        close(hwnd, s);
        tell(main, &text);
        return;
    }
    set_text(hwnd, IDC_L_WHERE, &text);
    s.shown = text.clone();
    let next = if s.listen.track.has_next {
        " Page Down goes to the next; Escape closes."
    } else {
        " Escape closes."
    };
    say(hwnd, &format!("{text}{next}"));
}

/// Whether a stream that failed can be fetched whole instead, once: YouTube
/// sometimes refuses an address it gave a moment ago (milestone 7 test, 1.3).
fn can_fetch(s: &State) -> bool {
    !s.whole
        && s.listen.track.page.is_some()
        && matches!(&s.listen.track.source, Source::Ready(a) if a.starts_with("http"))
}

/// The sound came, or a source gave none: checked each tick.
fn tick(hwnd: HWND, s: &mut State) {
    let came = match &s.listen.track.source {
        Source::Coming(rx) => match rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("it was not found.".into())),
        },
        Source::Ready(_) => None,
    };
    match came {
        Some(Ok(address)) => {
            let source =
                std::mem::replace(&mut s.listen.track.source, Source::Ready(address.clone()));
            match Player::open(&address, s.listen.speed, s.listen.cut_silence) {
                Ok(p) => {
                    // Started as one that came, so the name is not said again.
                    s.listen.track.source = source;
                    s.player = Some(p);
                    start(hwnd, s);
                    s.listen.track.source = Source::Ready(address);
                }
                Err(_) if can_fetch(s) => fetch_whole(hwnd, s),
                Err(why) => failed(hwnd, s, &why),
            }
            return;
        }
        Some(Err(why)) => {
            s.listen.track.source = Source::Ready(String::new());
            failed(hwnd, s, &why);
            return;
        }
        None => {}
    }
    let Some(p) = &s.player else { return };
    if let Some(why) = p.take_failure() {
        if (why == NO_SOUND && !s.whole) || can_fetch(s) {
            fetch_whole(hwnd, s);
        } else {
            failed(hwnd, s, &why);
        }
        return;
    }
    if p.take_ended() {
        s.failures = 0;
        let quiet = window().is_none() || asking(hwnd);
        if PLAY_NEXT.with(|p| p.get()) && s.listen.track.has_next {
            go(hwnd, s, true, !quiet);
            return;
        }
        if window().is_none() {
            // The quiet says it is over; the Status box says which it was.
            ui::note_behind(s.main, &format!("{} has ended.", s.listen.track.name));
            close(hwnd, s);
            return;
        }
        if quiet {
            show_where(hwnd, s);
            return;
        }
        say(
            hwnd,
            if s.listen.track.has_next {
                "Reached the end. Page Down plays the next one; Play or pause starts again; \
                 Escape closes."
            } else {
                "Reached the end. Play or pause starts again from the beginning; Escape closes."
            },
        );
    }
    show_where(hwnd, s);
}

/// A sound Media Foundation reads nothing from, because of its edit list:
/// fetched whole, or copied, into VidFetch's own folder without one, and
/// played from there.
fn fetch_whole(hwnd: HWND, s: &mut State) {
    let Source::Ready(source) = &s.listen.track.source else {
        return;
    };
    let source = source.clone();
    let page = s.listen.track.page.clone();
    s.player = None;
    s.whole = true;
    let text = "This one would not stream, so its sound is being fetched first. That can take a \
                little while for a long video. Please wait.";
    if window().is_some() {
        say(hwnd, text);
    } else {
        ui::note_behind(s.main, text);
    }
    let name: String = s
        .listen
        .track
        .key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .rev()
        .take(40)
        .collect();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(whole_copy(&source, page.as_deref(), &name));
    });
    s.listen.track.source = Source::Coming(rx);
    show_where(hwnd, s);
}

/// The sound of `page`, or the file `source`, saved whole without its edit
/// list; the copy's path. Kept with the downloads in progress, so playing it
/// again today needs no fetching.
fn whole_copy(source: &str, page: Option<&str>, name: &str) -> Result<String, String> {
    let dir = crate::ytdlp::local_dir().join("downloads");
    let _ = std::fs::create_dir_all(&dir);
    let to: PathBuf = dir.join(format!("listen-{name}.m4a"));
    if to.is_file() {
        return Ok(to.display().to_string());
    }
    let part = to.with_extension("part.m4a");
    if let Some(page) = page {
        let exe = crate::ytdlp::find().ok_or("yt-dlp is not on this computer.")?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        crate::ytdlp::fetch_sound(&exe, page, &part, &stop)?;
        crate::ytdlp::drop_edit_list(&part)?;
        std::fs::rename(&part, &to).map_err(|e| format!("it could not be saved: {e}"))?;
        return Ok(to.display().to_string());
    } else {
        std::fs::copy(source, &to).map_err(|e| format!("it could not be copied: {e}"))?;
    }
    crate::ytdlp::drop_edit_list(&to)?;
    Ok(to.display().to_string())
}

/// The sound stops, and where it was is remembered. The window is out of the
/// way at once, and gone once nothing is using it.
fn close(hwnd: HWND, s: &mut State) {
    if open_window() != Some(hwnd) {
        return;
    }
    let shown = window().is_some();
    keep_place(s);
    OPEN.with(|o| o.set(None));
    SHOWN.with(|o| o.set(false));
    FOLLOWS.with(|f| f.set(false));
    if let Some(p) = &s.player {
        p.pause();
    }
    s.player = None;
    crate::mediakeys::now(s.main, None);
    settle_ceiling();
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER);
        let _ = KillTimer(Some(hwnd), HUSH_TIMER);
        if shown {
            let _ = EnableWindow(s.cover, true);
            let _ = ShowWindow(hwnd, SW_HIDE);
            let _ = SetForegroundWindow(s.cover);
        }
        over(s, if shown { How::Closed } else { How::Unseen });
        let _ = PostMessageW(Some(hwnd), WM_GONE, WPARAM(0), LPARAM(0));
    }
}

/// Up and Down, or F12 and F11: the volume, by `by` percent. Outside the
/// Play window, where sound is lowered, what it is lowered to.
fn louder(hwnd: HWND, s: &State, by: i32) {
    let Some(p) = &s.player else {
        return say(hwnd, &waiting(s));
    };
    let ceiling = LEVEL.with(|l| l.get()).filter(|_| window().is_none());
    let (own, level) = moved(p.volume(), ceiling, by);
    if own != p.volume() || level.is_none() {
        p.set_volume(own as i32);
    }
    if let Some(level) = level.filter(|_| ceiling != level) {
        lower_to(Some(level));
        unsafe {
            let _ = PostMessageW(
                Some(s.main),
                WM_PLAY_LEVEL,
                WPARAM(level as usize),
                LPARAM(0),
            );
        }
    }
    let heard = level.map_or(p.volume(), |l| l.min(p.volume()));
    say(hwnd, &format!("Volume {heard} percent."));
}

/// The user's own volume and the ceiling over it, once what is heard has
/// moved by `by`. The one that decides what is heard moves; the other only
/// if it would be in the way.
fn moved(own: u32, ceiling: Option<u32>, by: i32) -> (u32, Option<u32>) {
    let to = |from: u32| (from as i32 + by).clamp(0, 100) as u32;
    match ceiling {
        None => (to(own), None),
        Some(c) if c < own => (own.max(to(c)), Some(to(c))),
        Some(c) => (to(own), Some(c.max(to(own)))),
    }
}

const VK_F6: u16 = 0x75;
const VK_F7: u16 = 0x76;
const VK_ESC: u16 = 0x1B;

/// The Play window's context menu: every key's work, with the key, to find
/// and learn them by. The key, whether Ctrl is down with it, and its words;
/// an empty line between groups.
const MENU: [(u16, bool, &str); 15] = [
    (VK_F7, false, "&Pause/resume\tF7"),
    (VK_NEXT.0, false, "&Next in the list\tPage Down"),
    (VK_PRIOR.0, false, "P&revious in the list\tPage Up"),
    (VK_F6, false, "&Leave it playing, and go to the list\tF6"),
    (0, false, ""),
    (VK_NEXT.0, true, "Next &chapter\tCtrl+Page Down"),
    (VK_PRIOR.0, true, "Previous c&hapter\tCtrl+Page Up"),
    (VK_T, false, "Say &where playing is\tT"),
    (0, false, ""),
    (VK_D, true, "&Download\tCtrl+D"),
    (VK_I, true, "Descr&iption\tCtrl+I"),
    (VK_K, true, "Co&mments\tCtrl+K"),
    (VK_T, true, "&Transcript\tCtrl+T"),
    (0, false, ""),
    (VK_ESC, false, "&Stop, and close the player\tEscape"),
];

/// Whether an item of the menu can do anything for what plays: greyed out if
/// not, as in VidFetch's other menus.
fn applies(s: &State, key: u16, ctrl: bool) -> bool {
    let t = &s.listen.track;
    match key {
        k if k == VK_NEXT.0 && !ctrl => t.has_next,
        k if k == VK_PRIOR.0 && !ctrl => t.has_previous,
        k if k == VK_NEXT.0 || k == VK_PRIOR.0 => s
            .chapters
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|c| !c.is_empty()),
        VK_D => t.download.is_some(),
        VK_I | VK_K => t.video.is_some(),
        VK_T if ctrl => t.video.is_some(),
        _ => true,
    }
}

/// Shift+F10, the Applications key or a right click in the window.
fn context_menu(hwnd: HWND, at: LPARAM) {
    let (x, y) = if at.0 as i32 == -1 {
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            let _ = GetWindowRect(
                windows::Win32::UI::Input::KeyboardAndMouse::GetFocus(),
                &mut r,
            );
        }
        (r.left + 8, r.bottom)
    } else {
        (
            (at.0 & 0xFFFF) as i16 as i32,
            ((at.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let s = state(hwnd);
        for (i, (key, ctrl, words)) in MENU.iter().enumerate() {
            if words.is_empty() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                continue;
            }
            let w = wide(words);
            let grey = if applies(s, *key, *ctrl) {
                MF_ENABLED
            } else {
                MF_GRAYED
            };
            let _ = AppendMenuW(menu, MF_STRING | grey, i + 1, PCWSTR(w.as_ptr()));
        }
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            x,
            y,
            None,
            hwnd,
            None,
        )
        .0;
        let _ = DestroyMenu(menu);
        id
    };
    let Some((key, ctrl, _)) = usize::try_from(chosen - 1).ok().and_then(|i| MENU.get(i)) else {
        return;
    };
    if window() != Some(hwnd) {
        return;
    }
    if *key == VK_ESC {
        close(hwnd, unsafe { state(hwnd) });
    } else if let Some(what) = key_for(*key, false) {
        ask(what);
    } else {
        act_on_key(hwnd, *key, false, *ctrl);
    }
}

/// Whether the key was down already, and repeats.
fn held(msg: &MSG) -> bool {
    msg.lParam.0 & (1 << 30) != 0
}

/// The keys of the window, anywhere in it except the Where playing is box,
/// whose text the arrows read. A dialog's own buttons do nothing with them,
/// so nothing is lost. The function keys, in any window of VidFetch's.
unsafe extern "system" fn keys(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == MSGF_DIALOGBOX as i32 {
        let msg = &*(lparam.0 as *const MSG);
        let down = |k: u16| GetKeyState(k as i32) < 0;
        if msg.message == WM_KEYDOWN && is_open() && !down(VK_CONTROL.0) {
            if let Some(what) = key_for(msg.wParam.0 as u16, down(VK_SHIFT.0)) {
                // Held down, only the volume goes on changing.
                if !held(msg) || matches!(what, Do::Quieter | Do::Louder) {
                    ask(what);
                }
                return LRESULT(1);
            }
        }
        if let Some(dialog) = window() {
            let ours = msg.hwnd == dialog || IsChild(dialog, msg.hwnd).as_bool();
            let in_box = [IDC_L_WHERE, IDC_L_KEYS]
                .iter()
                .any(|&id| GetDlgItem(Some(dialog), id).is_ok_and(|c| c == msg.hwnd));
            let key = msg.wParam.0 as u16;
            if msg.message == WM_KEYDOWN && ours && !in_box && handle(dialog, key) {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// A key pressed in the window; true if it was one of ours.
unsafe fn handle(dialog: HWND, key: u16) -> bool {
    let down = |k: u16| GetKeyState(k as i32) < 0;
    !down(VK_MENU.0) && act_on_key(dialog, key, down(VK_SHIFT.0), down(VK_CONTROL.0))
}

/// `key` with Ctrl in the Play window, for VF_PROBE (ui.rs).
#[cfg(debug_assertions)]
pub fn probe_key(key: u16) {
    if let Some(hwnd) = window() {
        act_on_key(hwnd, key, false, true);
    }
}

/// What a key does, pressed or chosen in the context menu.
fn act_on_key(dialog: HWND, key: u16, shift: bool, ctrl: bool) -> bool {
    let s = unsafe { state(dialog) };
    let wait = |s: &State| {
        if s.player.is_none() {
            say(dialog, &waiting(s));
            true
        } else {
            false
        }
    };
    match key {
        k if k == VK_LEFT.0 && !shift && !ctrl => skip(dialog, s, -STEP),
        k if k == VK_RIGHT.0 && !shift && !ctrl => skip(dialog, s, STEP),
        k if k == VK_T && !shift && !ctrl => {
            if !wait(s) {
                let p = s.player.as_ref().unwrap();
                let at = where_text(p.at(), p.secs());
                let chapter = chapter_words(s)
                    .map(|c| format!(", {c}"))
                    .unwrap_or_default();
                say(dialog, &format!("{at}, {}{chapter}.", how(p)));
            }
        }
        k if k == VK_HOME.0 && !shift && !ctrl => {
            if !wait(s) {
                // Said even while playing: it is a long way to go.
                s.player.as_ref().unwrap().seek(0.0);
                say(dialog, "At the start.");
                show_where(dialog, s);
            }
        }
        k if k == VK_END.0 && !shift && !ctrl => {
            if !wait(s) {
                let p = s.player.as_ref().unwrap();
                if p.secs() > 0.0 {
                    let to = p.seek(p.secs() - 10.0);
                    say(dialog, &format!("10 seconds from the end, {}.", clock(to)));
                }
                show_where(dialog, s);
            }
        }
        k if (k == VK_UP.0 || k == VK_DOWN.0) && shift && !ctrl => {
            let by = if k == VK_UP.0 {
                SPEED_STEP
            } else {
                -SPEED_STEP
            };
            let now = s.listen.speed;
            let new = match s.player.as_mut() {
                Some(p) => p.set_speed(now + by),
                None => {
                    let v = ((now + by) / SPEED_STEP).round() * SPEED_STEP;
                    v.clamp(crate::player::SLOWEST, crate::player::FASTEST)
                }
            };
            s.listen.speed = new;
            let said = if (new - now).abs() < 0.01 {
                format!(
                    "Already at {}, as {} as it goes.",
                    speed_words(new),
                    if by > 0.0 { "fast" } else { "slow" }
                )
            } else {
                format!("{}.", capital(&speed_words(new)))
            };
            say(dialog, &said);
            show_where(dialog, s);
        }
        k if (k == VK_UP.0 || k == VK_DOWN.0) && !shift && !ctrl => {
            louder(dialog, s, if k == VK_UP.0 { LOUDER } else { -LOUDER });
        }
        k if k == VK_NEXT.0 && ctrl && !shift => chapter(dialog, s, true),
        k if k == VK_PRIOR.0 && ctrl && !shift => chapter(dialog, s, false),
        k if k == VK_NEXT.0 && !shift && !ctrl => go(dialog, s, true, true),
        k if k == VK_PRIOR.0 && !shift && !ctrl => go(dialog, s, false, true),
        k if k == VK_D && ctrl && !shift => {
            // Taken out while it asks: what plays may have ended by then.
            let Some(mut download) = s.listen.track.download.take() else {
                say(dialog, "This is a download already.");
                return true;
            };
            let key = s.listen.track.key.clone();
            let said = download();
            if open_window() == Some(dialog) {
                let s = unsafe { state(dialog) };
                if s.listen.track.key == key {
                    s.listen.track.download = Some(download);
                }
                say(dialog, &said);
            }
        }
        k if (k == VK_I || k == VK_K || k == VK_T) && ctrl && !shift => {
            let what = match k {
                VK_I => Read::Description,
                VK_K => Read::Comments,
                _ => Read::Transcript,
            };
            let (main, t) = (s.main, &s.listen.track);
            match t.video.clone() {
                Some(id) => {
                    let name = t.name.clone();
                    ui::read_playing(dialog, main, what, id, name);
                }
                None => say(
                    dialog,
                    "VidFetch does not know which YouTube video this is.",
                ),
            }
        }
        _ => return false,
    }
    true
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    match message {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            OPEN.with(|o| o.set(Some(hwnd)));
            let s = state(hwnd);
            title(hwnd, s);
            set_text(hwnd, IDC_L_KEYS, KEYS);
            SetTimer(Some(hwnd), TIMER, TICK_MS, None);
            SetTimer(Some(hwnd), HUSH_TIMER, HUSH_MS, None);
            focus(hwnd, IDC_L_PLAY);
            open_ready(hwnd, s);
            0
        }
        // Closed already: only to go.
        WM_TIMER | WM_COMMAND if open_window() != Some(hwnd) => 0,
        WM_TIMER => {
            if wparam.0 == HUSH_TIMER {
                hush_opening(hwnd, state(hwnd));
            } else {
                tick(hwnd, state(hwnd));
                tell_keys();
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let s = state(hwnd);
            match id {
                IDC_L_PLAY => toggle(hwnd, s),
                IDC_L_BACK => skip(hwnd, s, -SKIP),
                IDC_L_FORWARD => skip(hwnd, s, SKIP),
                IDC_L_LEAVE => leave(hwnd, s),
                _ if id == IDCANCEL.0 => {
                    close(hwnd, s);
                    return 1;
                }
                _ => {}
            }
            0
        }
        WM_CONTEXTMENU if window() == Some(hwnd) => {
            context_menu(hwnd, lparam);
            1
        }
        WM_GONE => {
            let _ = DestroyWindow(hwnd);
            0
        }
        WM_NCDESTROY => {
            if open_window() == Some(hwnd) {
                OPEN.with(|o| o.set(None));
                SHOWN.with(|o| o.set(false));
            }
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut State;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            0
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_playing_is_said_in_whole_seconds() {
        assert_eq!(where_text(83.7, 311.6), "1:23 of 5:11");
        assert_eq!(where_text(0.0, 3725.0), "0:00 of 1:02:05");
        assert_eq!(where_text(61.0, 0.0), "1:01");
    }

    #[test]
    fn the_volume_that_is_heard_moves() {
        assert_eq!(moved(50, None, 5), (55, None));
        // Lowered to 30: that moves, not the user's own.
        assert_eq!(moved(80, Some(30), -5), (80, Some(25)));
        // Quieter than the ceiling already: the user's own moves.
        assert_eq!(moved(20, Some(30), 5), (25, Some(30)));
        assert_eq!(moved(30, Some(30), 5), (35, Some(35)));
        assert_eq!(moved(100, Some(98), 5), (100, Some(100)));
    }

    /// The keys are BlisStudio's, and the menu has no letter twice.
    #[test]
    fn keys_and_menu_letters() {
        assert_eq!(key_for(VK_F6, false), Some(Do::Window));
        assert_eq!(key_for(VK_F7, true), Some(Do::Stop));
        assert_eq!(key_for(0x7B, false), Some(Do::Louder));
        assert_eq!(key_for(0x79, false), None);
        let mut letters: Vec<char> = MENU
            .iter()
            .filter(|m| !m.2.is_empty())
            .map(|m| m.2.split_once('&').unwrap().1.chars().next().unwrap())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let n = letters.len();
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(letters.len(), n);
    }

    #[test]
    fn speeds_are_said_plainly() {
        assert_eq!(speed_words(1.0), "normal speed");
        assert_eq!(speed_words(1.25), "1.25 times as fast");
        assert_eq!(speed_words(2.0), "2 times as fast");
        assert_eq!(speed_words(0.75), "0.75 times, slower");
    }
}
