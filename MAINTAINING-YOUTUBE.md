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

It also covers the other things on the internet that VidFetch depends on: other video sites, and
GitHub, for yt-dlp, Deno and VidFetch's own updates.

## Keeping this check-up complete

**Every new or changed feature is weighed for this file before its milestone is finished.** Ask: does
it depend on something outside this computer that can change without us, such as YouTube's
answers, a site, a download address or yt-dlp's options? If not, nothing is needed here. If so:

1. Write a live test for it, marked `#[ignore]`, that prints what it found and fails when an answer
   comes back empty, not only when there is an error. Keep it to a few requests and under a minute.
2. Add it to the commands and the table in step 1 or 2, by its full name.
3. Say in the step for its area what to look at when it fails. Add a step if none fits.
4. If it falls back to something else when it breaks, say so, as that hides the break.
5. When a feature is removed or replaced, remove its lines.

The milestone's log entry says what was added here, or that nothing was needed.

`cargo test` helps: `upkeep` in `src/main.rs` fails, here and on GitHub, when a live test is not named
in this file, or a command here names a test that no longer exists. It cannot notice a feature
that has no live test at all: that is what the question above is for.

## Rules while doing it

- Work on a branch of its own, named `youtube-fix-<date>`. Commit in small steps. Ask before
  pushing, merging or releasing.
- Never touch the user's settings or yt-dlp: tests that need yt-dlp use a copy in a scratch
  folder, with `APPDATA` and `LOCALAPPDATA` pointed there (see `CLAUDE.md`).
- Live tests play silence; they never use the speakers.
- Run the tests of a step side by side where they do not depend on each other, but only one
  step at a time.
- Make as few requests to YouTube as the check-up needs. Asking too often is itself what gets a
  client refused ("Sign in to confirm you're not a bot").
- Report in `log.md`, as a new entry at the top: what was checked, what failed, what was
  changed, what is untested. Keep the chat reply short.

## Step 1: YouTube, directly

Run each, and keep the output for the log entry:

```
cargo test each_app_gives_a_sound_that_goes_on -- --ignored --nocapture
cargo test plays_from_youtube_in_pieces -- --ignored --nocapture
cargo test reads_the_whole_of_a_youtube_sound -- --ignored --nocapture
cargo test carries_on_when_the_address_expires -- --ignored --nocapture
cargo test live_youtube -- --ignored --nocapture
cargo test youtube_answers_the_new_questions -- --ignored --nocapture
```

What each tells:

| Test | Checks | If it fails |
|---|---|---|
| `each_app_gives_a_sound_that_goes_on` | each of YouTube's apps on its own: a sound, readable past its first megabyte | Step 3 |
| `plays_from_youtube_in_pieces` | finding, starting and jumping, through the real player | Step 3, or Step 4 if finding works |
| `reads_the_whole_of_a_youtube_sound` | every piece of a whole song read, with no gap | Step 4 |
| `carries_on_when_the_address_expires` | an expired address is replaced, and reading carries on | Step 4 |
| `live_youtube`, `youtube_answers_the_new_questions` | search, channels, playlists, related videos, comments, details | Step 5 |

An app that fails for one video but works for another is normal: YouTube refuses some clients for
some videos. Worry when an app fails for every video, two check-ups running.

## Step 2: downloads, other sites and updates

`APPDATA` and `LOCALAPPDATA` must point at a scratch folder for all of these. The downloads also
need a copy of the user's yt-dlp in its `VidFetch\tools`, and `VF_OUT`, a folder of their own.
`fetches_the_folder_build` and `deno_is_fetched` need an empty scratch folder instead.

```
VF_URL=https://www.youtube.com/watch?v=jNQXAC9IVRw VF_CAPTIONS=1 cargo test end_to_end -- --ignored --nocapture
VF_URL=https://www.youtube.com/watch?v=jNQXAC9IVRw VF_FORMAT=mp3 cargo test end_to_end -- --ignored --nocapture
VF_URL=https://commons.wikimedia.org/wiki/File:Big_Buck_Bunny_Trailer_400p.ogv cargo test end_to_end -- --ignored --nocapture
cargo test fetches_the_folder_build -- --ignored --nocapture
cargo test deno_is_fetched -- --ignored --nocapture
cargo test installs_the_newest_release_in_place -- --ignored --nocapture
VF_PIP_YTDLP=<path> cargo test one_installed_by_pip_refuses_and_is_recognised -- --ignored --nocapture
```

| Test | Checks | If it fails |
|---|---|---|
| `end_to_end`, with captions | an MP4 and its `.srt` captions; look for both files | is yt-dlp the newest? Then the options in `src/ytdlp.rs` and `src/job.rs` |
| `end_to_end`, `mp3` | sound only, made into MP3 | as above; if the download worked, `src/media.rs` |
| `end_to_end`, Wikimedia | a site other than YouTube | try another site before blaming VidFetch |
| `fetches_the_folder_build` | yt-dlp fetched from GitHub, checked and run | the release's file names or checksum list, in `src/ytdlp.rs`. Urgent: every new user's first start does this by itself, and only home's "Set up downloading" line shows that it failed |
| `deno_is_fetched` | the same for Deno | as above |
| `installs_the_newest_release_in_place` | VidFetch's own update, from its latest release | the release's files, or GitHub's answer, in `src/newer.rs` |
| `one_installed_by_pip_refuses_and_is_recognised` | an older yt-dlp installed by pip will not update itself, and VidFetch knows why | yt-dlp's words have changed: `refusal` in `src/ytdlp.rs` |

`one_installed_by_pip_refuses_and_is_recognised` needs a yt-dlp from pip in a scratch folder, and an
**older** one, as the newest says it is up to date instead of refusing. In that folder:
`python -m venv v`, then `v/Scripts/python -m pip install --no-deps "yt-dlp<YYYY.MM"`, with this
month's year and month. `VF_PIP_YTDLP` is then the whole path of `v\Scripts\yt-dlp.exe`. If it
breaks, updating only says yt-dlp's own words, without offering the command to copy.

Live tests that are **not** part of the check-up, as they need a file or an address given by hand and
nothing outside this computer can break them: `takeout_zip`,
`joins_picture_and_sound_and_makes_an_mp3`, `reads_sound`, `plays_pauses_and_skips`,
`plays_faster`, `lowers_for_the_time_being`, `says_when_there_is_no_sound`, `streams_from_a_web_address`. Run them when
changing the code they cover.

If everything in steps 1 and 2 passes, and `each_app_gives_a_sound_that_goes_on` shows every app
working, write a short log entry saying so, and stop.

## Step 3: an app no longer gives the sound

The apps are in `APPS`, in `src/youtube.rs`. Each is a client name and version, a device and its
operating system, and a user agent. The reason printed says what happened:

- **"Sign in to confirm you're not a bot", or a version error:** the client's version is too old,
  or the client is suspected. Find the current values:
  1. yt-dlp's source, `yt_dlp/extractor/youtube/_base.py`, `INNERTUBE_CLIENTS`: it is kept up to
     date, and has every client's name, version, device and user agent.
  2. lib_YTPYP (`github.com/amanKG777/lib_YTPYP`, `src/innertube.rs`), from which these came.
  3. NewPipe Extractor, `YoutubeParsingHelper.java`.
  Update the values, run `each_app_gives_a_sound_that_goes_on` again.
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

## Step 4: the sound is found but will not play or jump

`src/stream.rs` reads YouTube's sound in 1 MB pieces, and jumps by the index (`sidx`) at the start
of the file. If a test fails here:

- Status 403 on pieces: the address needs something added (YouTube once required `cpn`, the
  playback nonce, for some clients). Compare with how yt-dlp fetches the same format.
- Jumps slow again, or land in the wrong place: check that `index()` still finds the `sidx` box
  (YouTube might move it, or stop sending one). Without one, VidFetch lets Media Foundation find
  the place itself, which works but is slow on long videos.
- Read the `reads_the_whole_of_a_youtube_sound` output for gaps.

## Step 5: search, channels or playlists come back empty

These read YouTube's web pages' own API, through the `WEB` client in `CONTEXT`, in
`src/youtube.rs`. YouTube changes the layout of its answers now and then:

- Save one real answer to a scratch file, and look for where the videos now sit. New kinds of
  item have appeared before (`lockupViewModel`).
- Add the new layout to the parsing (`walk`, `video_of`, `lockups`), keeping the old one.
- Bump `clientVersion` in `CONTEXT` to a recent one if YouTube complains of an old client.

Search falls back to yt-dlp meanwhile, so it still works, slowly.

## Step 6: finish

1. `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and the live tests again.
2. If anything changed, raise the version (the last number, or the beta number) in `Cargo.toml`,
   and add a line to `release-notes.md`.
3. Write a manual test, `test-youtube-fix-<date>.txt`, in the usual form: a few steps, each with
   `ANSWER:`, covering what changed. Usually: search, play, jump in a long video.
4. Log entry, then ask whether to release. Once released, the user updates from Help,
   Check for a newer version, or from the release page.
