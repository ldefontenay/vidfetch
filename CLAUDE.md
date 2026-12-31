# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

# VidFetch

A small Windows app: an accessible interface for YouTube (search, listen, follow channels, playlists,
download), with a screen reader first, which can also download from other video sites, as video (MP4)
or sound only (M4A or MP3). It began as a subset of [Video Scribe](../videoscribe) and shares its
window, list of downloads, yt-dlp handling and Media Foundation code.

**`PLAN.md` is the source of truth** for decisions and milestones. `log.md` holds findings and questions,
newest entry at the top.

## Where things stand

Split off from a Video Scribe session on 2 November 2026; this repository is now worked on on its own.

- Everything up to `m14-links` is on `main`, tested, and released as 0.8.0-beta.1 (28 November 2026).
- `m16-v1` is version 1.0, built and awaiting the user's test (log entries 21, 24 and 25). It includes `m15-upkeep`.
  Version 1.1 is log entry 19.
- The repository is **public** since 10 November 2026; the guide is at
  https://ldefontenay.github.io/vidfetch/userguide/. v0.7.0-beta.1 is published as an ordinary
  release titled beta (a pre-release would break the README's "latest" links). Never put private
  details in anything committed now. Pushing `src/help.html` to `main` republishes the online guide,
  so merge a feature into `main` only when releasing it.
- `src/announce.rs` raises UI Automation notifications on a provider of its own, and uses a hidden
  live region when NVDA is running. `hush()` stops JAWS through its COM API for the quiet Play window.
- Deno is optional, in `tools\deno`, fetched on request; yt-dlp starts it, not VidFetch.
- `src/ui/online.rs` is the YouTube window (IDD_BROWSE): search, new videos, channels, a channel's
  videos and playlists, a playlist, recently played. It runs its own message loop in front of the
  disabled main window and shares the main window's `App`. `src/ui/category.rs` holds the
  categories. Both are children of `ui.rs` and use its private items.
- The Play window (`listen.rs`) is modeless, owned by the main window, and hidden, not closed, when left
  with F6. `show` returns at once; the main window hears WM_PLAY_OVER when it goes. What it plays next
  comes from a closure with its own copy of the list, as the YouTube window may be gone by then. Its
  function keys work through a message hook, and in both message loops through
  `listen::dialog_message`. Never hold its state across a question: take the closure out first.
- `src/options.rs` is the one Options window (IDD_OPTIONS, Ctrl+comma); the Options menu keeps four quick
  settings. `src/report.rs` is Help, Report a problem. `src/choose.rs` has the keys that choose several
  items (LBS_EXTENDEDSEL lists): what acts on one item uses `choose::focused`, what acts on all of them
  goes through `on_several`. Each list's context menu is built by a `menu_for` or `several_menu`, whose
  letters a test checks.
- yt-dlp is fetched without asking at first start (`ui::set_up`, `ytdlp::get`), as the user decided in the
  milestone 13 test (7.5). One already installed offers VidFetch's own copy once.
- The WM_CLOSE of the YouTube window ends the whole app; Escape and Close window go back to downloads.
- `ytdlp::find` picks VidFetch's own copy first, then one on the PATH; Options can turn that round.
- yt-dlp is fetched as the release's folder build, `yt-dlp_win.zip`, into
  `%LOCALAPPDATA%\VidFetch\tools\yt-dlp`, and VidFetch updates it itself by checksum. An older single
  `tools\yt-dlp.exe` is still used until its next update replaces it.
- The repository is https://github.com/ldefontenay/vidfetch, created by the user. Still ask before pushing.
- The user now uses VidFetch for real: their settings are in `%APPDATA%\VidFetch` and yt-dlp in
  `%LOCALAPPDATA%\VidFetch\tools`. Test with `APPDATA` and `LOCALAPPDATA` pointed at a temporary
  folder (copy yt-dlp.exe into its `VidFetch\tools`), and `USERPROFILE` too, or the default output folder is
  their real one. Never touch theirs.
- Listening gets YouTube's sound address itself (`youtube::sound`, as the Vision Pro then Android VR
  app; the iPhone app's addresses stop after 1 MB) with yt-dlp as the fallback, and `src/stream.rs`
  reads googlevideo sound in 1 MB pieces as an IStream for Media Foundation, jumping by the file's
  `sidx` index.
- `m14-links`: Options, Play YouTube links I copy (clipboard listener, comes to the front and
  plays); a global hotkey, Ctrl+Win+Y by default, typed as words (`hotkey.rs`, from StableSound;
  now in the Options window); Help, Check for a newer version installs the update, checked by GitHub's SHA-256;
  only one VidFetch runs (a named mutex). `VF_PROBE=options` opens the Options window at start, for the
  probe; `play` and `leave` play the first download. In a debug build, VF_PROBE can also be a list of
  command numbers, done one by one with what each left printed (`probe_step` in ui.rs: also `c2` chooses row 2 as well, `k75`
  is Ctrl+K in the Play window, `x` and `y` answer no and yes, `0` waits, `q` is Alt+F4); with
  VF_SILENT=1 nothing is heard. MAINTAINING-YOUTUBE.md is the monthly check-up.
- Video Scribe's yt-dlp encoding fix (`--encoding utf-8`) came from here and lives in that repository.

## Editing practice

Python edit scripts: write the `.py` with the Write tool, with raw strings (`r'''...'''`). Bash heredocs
mangle backslashes, and a backslash-newline in a Rust string inside a non-raw Python string is swallowed.

Sibling projects are the reference for house style and code to reuse: `..\videoscribe` (most of this
app came from there), `..\NoteFetch` (the list and naming), `..\PhotoScribe`. Read them freely; never
modify them from a VidFetch session.

## Working with the user

- The user is blind and uses JAWS. **Findings, plans and questions go in `log.md`, with the newest entry at
  the top.** Each question is followed by an `ANSWER:` line. Keep terminal replies short and point to the file.
- Manual tests go in `test-milestone-N.txt`: plain text, one step at a time, each followed by `ANSWER:`,
  plus an "ANYTHING ODD:" line in each section. Never put manual steps in chat.
- Load the `accessible-windows-apps` skill before any UI work, and run its probe before asking the user to test.
- Do not grey out a control to express a constraint: every control stays enabled and says what it did.
  **Menu items are the exception**: the user asked for those that cannot apply to be greyed out as the
  menu opens (milestone 4 test, section 1). Do it in the `WM_INITMENUPOPUP` handler.

## Wording in the app and the guide

The user asked for elegant wording, not only clear wording (milestone 14 test, 5.1). Write full, natural
sentences in plain British English, as in a well-made Windows program:

- "Press Enter to play it", not "Enter plays it". "Removed X from the list", not "Took X off the list".
- "Select", "selected" and "current item", not "choose", "chosen" and "the one you are on".
- "Loading" for looking something up, "downloading" for files, "installed" for yt-dlp and Deno. Not "fetch",
  "get" on its own, or "is here now".
- "The developer", "your own installation", "in the background". Avoid "the one", "its own" and "by itself".
- State what happened, then what the user can do. One idea to a sentence; no semicolons in speech.

## Non-negotiable constraints

1. Accessibility is the product. Everything must be usable without sight.
2. Real Win32 controls from an rc.exe dialog template. No drawn-UI toolkit.
3. Keyboard first. Every state change the user causes is audible or announced.
4. Small. Prefer Windows built-ins (Media Foundation, WinHTTP, CNG, the property system) to crates.
   **FFmpeg does not ship**: Media Foundation joins YouTube's separate picture and sound.
5. Nothing starts a second process except `yt-dlp.exe`, with one exception the user agreed to (log
   entry 14, Q2): after Help, Check for a newer version installs an update, VidFetch starts the new
   copy of itself (`newer::restart`).
6. A download is written under a temporary name and renamed when whole, never half-written under its
   real name.

## Commands

```
cargo build / cargo run / cargo build --release
cargo test <name>          # a single test
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
# A real download, without the window (needs the network):
VF_URL=<address> VF_OUT=<folder> [VF_FORMAT=m4a|mp3] [VF_WHOLE=1] [VF_STOP_AT=3] [VF_CAPTIONS=1] \
    cargo test end_to_end -- --ignored --nocapture
```

## Session hygiene

- Use a branch for each milestone. Docs-only changes can go straight to `main`.
- **Before a milestone is finished, weigh each new or changed feature for `MAINTAINING-YOUTUBE.md`**
  (its section "Keeping this check-up complete"). Anything that depends on YouTube, another site,
  yt-dlp or GitHub gets a live `#[ignore]` test and a line there. Say in the log entry what was added,
  or that nothing was needed. `cargo test` fails if a live test is missing from that file.
- Before a release, go through steps 1 and 2 of that file.
- Commit in small steps. Ask before pushing. Say plainly what is untested.
- Never commit downloaded media, yt-dlp, or build output.
- When testing the app, point its output folder at a scratch folder, and put the user's settings back.
  Setting `APPDATA` and `LOCALAPPDATA` to scratch folders for the test leaves theirs untouched.

## Provenance and licences

- **Video Scribe**, **NoteFetch**, **Photo Scribe**: same author, MIT; code reused with a note in each
  module saying where it came from.
- **lib_YTPYP** (MIT, Aman Kumar Gupta), the library of foo_ytpyp: the method of asking YouTube's app
  clients for the sound, and reading it in pieces. Its client details are reused, with a note in
  `youtube.rs` and `stream.rs`.
- **yt-dlp** (Unlicense): downloaded at run time from its GitHub release, checked against its checksum,
  never shipped.
