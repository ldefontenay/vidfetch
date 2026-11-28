# Keeping VidFetch working with YouTube

A check-up for Claude to go through, on a schedule (once a month is plenty) or when something
stops working. Ask: "Go through MAINTAINING-YOUTUBE.md."

VidFetch talks to YouTube in two ways, and either can break when YouTube changes something:

- **Directly** (`src/youtube.rs`, `src/stream.rs`): search, channels, playlists, comments, video
  details, and the sound for listening. Nothing updates this by itself: a fix needs a new VidFetch.
- **Through yt-dlp** (`src/ytdlp.rs`): downloads, transcripts, other sites, and the fallback for
  search and listening. yt-dlp updates itself, so this mostly heals on its own.

Because each direct use falls back to yt-dlp, a break usually makes VidFetch **slower, not
broken**. The check-up finds such a hidden break before the user notices it.

## Rules while doing it

- Work on a branch of its own, named `youtube-fix-<date>`. Commit in small steps. Ask before
  pushing, merging or releasing.
- Never touch the user's settings or yt-dlp: tests that need yt-dlp use a copy in a scratch
  folder, with `APPDATA` and `LOCALAPPDATA` pointed there (see `CLAUDE.md`).
- Live tests play silence; they never use the speakers.
- Make as few requests to YouTube as the check-up needs. Asking too often is itself what gets a
  client refused ("Sign in to confirm you're not a bot").
- Report in `log.md`, as a new entry at the top: what was checked, what failed, what was
  changed, what is untested. Keep the chat reply short.

## Step 1: the live tests

Run each, and keep the output for the log entry:

```
cargo test each_app -- --ignored --nocapture
cargo test from_youtube -- --ignored --nocapture
cargo test whole_of_a_youtube -- --ignored --nocapture
cargo test expires -- --ignored --nocapture
cargo test live_youtube -- --ignored --nocapture
cargo test youtube_answers_the_new_questions -- --ignored --nocapture
```

What each tells:

| Test | Checks | If it fails |
|---|---|---|
| `each_app` | each of YouTube's apps on its own: a sound, readable past its first megabyte | Step 2 |
| `from_youtube` | finding, starting and jumping, through the real player | Step 2, or Step 3 if finding works |
| `whole_of_a_youtube` | every piece of a whole song read, with no gap | Step 3 |
| `expires` | an expired address is replaced, and reading carries on | Step 3 |
| `live_youtube`, `youtube_answers_the_new_questions` | search, channels, playlists, details | Step 4 |

If everything passes, and `each_app` shows every app working, write a short log entry saying so, and stop.

An app that fails for one video but works for another is normal: YouTube refuses some clients for
some videos. Worry when an app fails for every video, two check-ups running.

## Step 2: an app no longer gives the sound

The apps are in `APPS`, in `src/youtube.rs`. Each is a client name and version, a device and its
operating system, and a user agent. The reason printed says what happened:

- **"Sign in to confirm you're not a bot", or a version error:** the client's version is too old,
  or the client is suspected. Find the current values:
  1. yt-dlp's source, `yt_dlp/extractor/youtube/_base.py`, `INNERTUBE_CLIENTS`: it is kept up to
     date, and has every client's name, version, device and user agent.
  2. lib_YTPYP (`github.com/amanKG777/lib_YTPYP`, `src/innertube.rs`), from which these came.
  3. NewPipe Extractor, `YoutubeParsingHelper.java`.
  Update the values, run `each_app` again.
- **"it gave no sound VidFetch can play":** the answer came, but the sound's addresses are
  scrambled (`signatureCipher`) for that client now. Swap in another client from yt-dlp's list
  that yt-dlp marks as not needing a JavaScript player or a PO token.
- **The sound stops after the first megabyte (403 on the third megabyte):** that client now needs
  a "proof of origin" token, which VidFetch cannot make. Remove it from `APPS`, as was done for the
  iPhone app (log entry 13), and find another.
- **Every client fails, everywhere:** say so plainly in the log. Listening still works through
  yt-dlp, more slowly. Look at what yt-dlp's latest release notes say about YouTube, and at
  lib_YTPYP's and NewPipe's recent changes; one of them has usually found the way already.

The order of `APPS` matters: the one that works for the most videos goes first.

## Step 3: the sound is found but will not play or jump

`src/stream.rs` reads YouTube's sound in 1 MB pieces, and jumps by the index (`sidx`) at the start
of the file. If a test fails here:

- Status 403 on pieces: the address needs something added (YouTube once required `cpn`, the
  playback nonce, for some clients). Compare with how yt-dlp fetches the same format.
- Jumps slow again, or land in the wrong place: check that `index()` still finds the `sidx` box
  (YouTube might move it, or stop sending one). Without one, VidFetch lets Media Foundation find
  the place itself, which works but is slow on long videos.
- Read the `whole_of_a_youtube` output for gaps.

## Step 4: search, channels or playlists come back empty

These read YouTube's web pages' own API, through the `WEB` client in `CONTEXT`, in
`src/youtube.rs`. YouTube changes the layout of its answers now and then:

- Save one real answer to a scratch file, and look for where the videos now sit. New kinds of
  item have appeared before (`lockupViewModel`).
- Add the new layout to the parsing (`walk`, `video_of`, `lockups`), keeping the old one.
- Bump `clientVersion` in `CONTEXT` to a recent one if YouTube complains of an old client.

Search falls back to yt-dlp meanwhile, so it still works, slowly.

## Step 5: finish

1. `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and the live tests again.
2. If anything changed, raise the version (the last number, or the beta number) in `Cargo.toml`,
   and add a line to `release-notes.md`.
3. Write a manual test, `test-youtube-fix-<date>.txt`, in the usual form: a few steps, each with
   `ANSWER:`, covering what changed. Usually: search, play, jump in a long video.
4. Log entry, then ask whether to release. Once released, the user updates from Help (when that
   exists) or from the release page.
