# Privacy

Kritzel is a note-taking app that works on your computer. **It collects no
data about you, and it does not send anything over the network.**

This is the policy for Kritzel as released on GitHub, Flathub and the
Microsoft Store. It applies to the version it ships with; the source code is
open, so you can check every statement below.

## What Kritzel stores, and where

All of it stays on your device:

- **Your notes.** Notebooks, folders, imported PDFs and images live as files
  in your library folder (by default `Documents/Kritzel`; you can change it
  in the preferences). Kritzel never uploads them.
- **Settings.** Preferences, favorites and similar choices are saved in your
  user configuration folder.
- **Log files.** Kritzel writes a log of the current and the previous
  session to `kritzel/` in your user state folder (on Linux usually
  `~/.local/state/kritzel/`, on Windows `%LOCALAPPDATA%\kritzel\`). They
  contain technical messages, not the content of your notes.

## What Kritzel does not do

- No accounts, no sign-in, no cloud sync.
- No analytics, telemetry, crash reporting or advertising.
- No update checks and no other connections to the internet. The Microsoft
  Store or your Linux software center delivers updates, not Kritzel itself.
- No access to your camera or microphone.

## Things you start yourself

- **Debug report.** In the About dialog, "Troubleshooting" shows versions,
  system information, input devices and the recent log, so you can attach
  it to a bug report. It never contains note content, and your home folder
  is shortened to `~`. Kritzel only shows the text; nothing is sent unless
  you copy it and post it yourself.
- **Links.** If you click a link in a text box, your system opens it in your
  web browser. Kritzel does not load the page.
- **Export, import and sharing.** Files you export or copy go where you put
  them. Kritzel does not track them.

## Other software

Kritzel runs on your system's GTK and libadwaita libraries. The Microsoft
Store, Flathub, GitHub and your operating system have their own privacy
policies; they apply when you download or update Kritzel through them.

## Changes

If a later version changes any of this, for example by adding handwriting
recognition that uses an online service, this file is updated in the same
release, and it will be an opt-in feature. The recognition planned in the
[roadmap](docs/roadmap.md) is designed to run on your device.

## Questions

Ask in [Discussions](https://github.com/datend3nker/Kritzel/discussions).
Security problems are reported privately, see [SECURITY.md](SECURITY.md).
