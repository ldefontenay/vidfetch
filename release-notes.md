VidFetch is an accessible way into YouTube on Windows: search, listen, follow channels without an account, read comments and transcripts, and download what you want to keep, as sound or video. It is built for screen reader users first, and works fully by keyboard.

This is the second beta. Please say what goes wrong, on the [issues page](https://github.com/ldefontenay/vidfetch/issues).

## Download

- **vidfetch.exe**: the program itself. Nothing to install: put it in a folder of its own and run it. If you have the first beta, replace it with this one; your settings, channels and downloads stay as they are.
- **vidfetch.zip**: the same, zipped, for when a browser or email will not pass an exe.

Windows SmartScreen may warn that the app is unrecognised, because it is not yet signed. Choose "More info", then "Run anyway".

## What is new

- **YouTube Home Menu.** VidFetch now opens on a short list of everything it does: Search YouTube, New videos from your channels, Your channels, Recently played, Listen to or download a web address, and Your downloads. Arrow to one and press Enter.
- **Getting back home.** Backspace goes back one list at a time, as far as home, and Ctrl+Y goes straight there. In your downloads, Backspace at the top level opens home too. Escape still goes to your downloads.
- **For people who mainly download,** Options menu, Start in YouTube home, can be turned off.
- **The YouTube window now has the Options menu,** so you can choose sound or video, the picture quality and the rest without leaving it.
- **Listening starts in a second or two, and jumping is instant.** VidFetch now asks YouTube for a video's sound directly, the way YouTube's own apps do, instead of waiting about 15 seconds for yt-dlp. It reads the sound a piece at a time, so jumping ahead takes about a second, even hours into a long video, and a slow moment on YouTube's side no longer breaks the sound up. If YouTube refuses, VidFetch falls back to yt-dlp. The idea comes from aman's foo_ytpyp for foobar2000.
- **YouTube links from other programs.** Copy a YouTube link anywhere, in your browser, email or a Mastodon app, and press **Ctrl+Win+Y**: VidFetch comes to the front and plays it. Or turn on **Options, Play YouTube links I copy**, and a copied YouTube link plays at once, behind whatever you are doing. The hotkey can be changed, or turned off, in the Options menu.
- **Updating from the Help menu.** Check for a newer version now installs it: VidFetch fetches the new version, checks it, and starts again by itself, with your settings, channels and downloads as they were. From this version on, no more downloading by hand.
- **The original voice.** Where a video has its sound in several languages, listening plays the original voice, not an AI-dubbed one. Downloads already did.
- **Smoother start when listening.** The Play window no longer freezes for a moment while a video's sound is opened, which could make the screen reader go quiet.
- A new welcome for first-time users, and the [guide](https://ldefontenay.github.io/vidfetch/userguide/) is updated.

## Tested with

JAWS on Windows 11, through eight rounds of testing by its developer, who is blind; NVDA and Narrator in one round.

VidFetch is free, under the MIT licence. It is an independent program, not made, endorsed or supported by YouTube or Google. Only download what you have the right to.
