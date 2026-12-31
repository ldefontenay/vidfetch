VidFetch is an accessible way into YouTube on Windows: search, listen, follow channels without an account, read comments and transcripts, and download what you want to keep, as sound or video. It is built for screen reader users first, and works fully by keyboard.

This is version 1.0. Thank you to everyone who tried the betas and wrote in: much of what is new comes from you. Please say what goes wrong, or what you would like, with Help, Report a problem, or on the [issues page](https://github.com/ldefontenay/vidfetch/issues).

## Download

- **vidfetch.exe**: the program itself. Nothing to install: put it in a folder of its own and run it.
- **vidfetch.zip**: the same, zipped, for when a browser or email will not pass an exe.

If you have the second beta, choose Help, Check for a newer version, and VidFetch installs this one itself. Your settings, channels and downloads stay as they are.

Windows SmartScreen may warn that the app is unrecognised, because it is not yet signed. Choose "More info", then "Run anyway".

## What is new

- **Background playing.** Press **F6** in the Play window, and the sound plays on while you search, download, read comments or anything else. F6 again takes you back.
- **Keys that work in every VidFetch window** while something plays: F7 pauses and carries on, Shift+F7 stops, F8 says what is playing, F9 and Shift+F9 go to the next and the previous, F11 and F12 make it quieter and louder. They are also in the new Playing menu, Alt+A.
- **Your keyboard's own play keys,** or your headset's buttons, control VidFetch from any program.
- **Description, comments and transcript in the Play window,** with Ctrl+I, Ctrl+K and Ctrl+T, for what is playing. Shift+F10 there lists everything the window can do.
- **A lower volume when playing in the background, if you like.** With one option on, the sound goes down when you leave the Play window, or read a description, comments or a transcript there, and back up when you return.
- **Choose several items** in any list, with Ctrl+Space, Shift with the arrows, or Ctrl+A, then play them one after another, download them, move them to a category or delete them, all at once.
- **Fuller context menus.** Shift+F10 in every list has everything that can be done there, with its keyboard shortcut.
- **The File menu is everywhere.** YouTube home and the main window now have the same File, Playing, Options and Help menus, so you no longer need to know which window has what. Alt+F4 closes VidFetch from either.
- **All options in one window.** Ctrl+comma opens it. The Options menu keeps only the few you may change often.
- **Nothing to set up.** VidFetch fetches yt-dlp, the program it downloads with, by itself the first time it starts, if your computer has none. Get or update yt-dlp, in the File menu, updates it.
- **If you installed yt-dlp yourself,** for example with pip, and it cannot update itself, VidFetch says why, and offers to fetch and look after a copy of its own, or to copy the command that updates yours. From now on, VidFetch's own copy is used once there is one; an option uses yours instead. Help, About says which is in use.
- **Report a problem,** in the Help menu, starts an email with the right headings, or opens the issues page.

The [guide](https://ldefontenay.github.io/vidfetch/userguide/) covers all of it.

## Tested with

JAWS on Windows 11, by its developer, who is blind, through every version; NVDA and Narrator in one round of an earlier beta.

VidFetch is free, under the MIT licence. It is an independent program, not made, endorsed or supported by YouTube or Google. Only download what you have the right to.
