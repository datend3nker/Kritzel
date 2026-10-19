# Development setup

How to get a machine ready to build Kritzel. Tested on **Ubuntu 26.04 LTS**.

## Ubuntu

Install the build tools, the GTK4 and libadwaita development files,
GtkSourceView and libspelling for spell checking in text boxes, gettext for
translations, and `rustup` to manage the Rust toolchain:

```sh
sudo apt update
sudo apt install build-essential pkg-config git gettext \
    libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libspelling-1-dev rustup
```

The Rust version is pinned in `rust-toolchain.toml`. The first `cargo`
command inside the repository makes `rustup` install it, together with
`rustfmt` and `clippy`. To update Rust, change the version there.

Inside the cloned repository, check that everything is found:

```sh
cargo --version
pkg-config --modversion gtk4 libadwaita-1
msgfmt --version | head -1
```

## Windows

Kritzel does not run on Windows yet (roadmap E13). For trying the build,
the CI job `windows` in `.github/workflows/ci.yml` shows the steps: GTK and
the other libraries come from [MSYS2](https://www.msys2.org/), in its
UCRT64 environment, and Rust builds for the GNU target, which links with
them. *Not verified on a Windows machine yet;* the CI job is the
reference.

In the "MSYS2 UCRT64" shell:

```sh
pacman -S --needed git mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-pkgconf \
    mingw-w64-ucrt-x86_64-gtk4 mingw-w64-ucrt-x86_64-libadwaita \
    mingw-w64-ucrt-x86_64-gtksourceview5 mingw-w64-ucrt-x86_64-libspelling \
    mingw-w64-ucrt-x86_64-gettext-tools
```

Install `rustup` for Windows, then add the pinned version for the GNU
target and use it for this shell:

```sh
version=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
rustup toolchain install "$version-x86_64-pc-windows-gnu" --component clippy
export RUSTUP_TOOLCHAIN="$version-x86_64-pc-windows-gnu"
cargo run
```

## Pen input and WSL

Kritzel is built around pen input. Under WSL2 (WSLg) GTK apps run, but tablet
pressure and tilt may not be passed through. *Not verified yet.* For work on
input and latency, use a native Linux installation with a real pen device.

To see what your pen reports, start Kritzel with debug messages enabled and
write on the canvas:

```sh
G_MESSAGES_DEBUG=kritzel cargo run
```

Every pen event is logged with position, pressure, tilt, eraser end and
device. Values the device does not report show up as `None`. `backlog` counts the
motion events GTK merged into this one since the last frame; the canvas does
not draw them yet.

A mouse can draw too, so the canvas can be tried without a pen. It has no
pressure axis and always draws at full width. Fingers on a touch screen
never draw; they scroll the pages, and two fingers zoom. Without a touch
screen, hold Ctrl and turn the scroll wheel to zoom.

## Logs and debug report

Kritzel writes its log to `~/.local/state/kritzel/kritzel.log` (or
`$XDG_STATE_HOME/kritzel/`). On start, the previous log is kept as
`kritzel.log.old`, so the log of a session that crashed survives. Rust panics
are written to the log with a backtrace. GTK's own info and debug messages
are left out of the file; its warnings and errors stay in.

**Main Menu › About Kritzel › Troubleshooting** shows a debug report:
versions, system, input devices, pen tools used, and the end of both log
files. It can be copied or saved and attached to an issue. Paths in the home
directory are shortened to `~`; the report never contains note content.

**Main Menu › Detailed Logging** adds Kritzel's debug messages, such as
every pen event, to the log file until the app is closed. Starting with
`G_MESSAGES_DEBUG=kritzel` switches it on from the start.

## Debug tools

Debug tools are switched on with `KRITZEL_DEBUG`, a comma-separated list:

```sh
KRITZEL_DEBUG=stylus cargo run
```

- **`stylus`:** the mouse acts as a pen, for working without a tablet (for
  example under WSL). Keys `1` to `9` set the pressure to 10 % to 90 %, `0`
  to 100 %, and `e` switches between the tip and the eraser end. Kritzel
  treats these samples exactly like those of a real pen; only GTK's own
  tablet handling is skipped. Tilt is not simulated.
- **`overlay`:** the notebook shows the values of the latest pen event in a
  corner: device, position, pressure, tilt, eraser end, backlog and zoom.
- **`latency`:** the notebook measures the time from a pen event to the end
  of painting the frame that shows its ink. The top corner shows the median
  and 95th percentile of the last 120 frames; each stroke's numbers go to
  the log. It counts the newest event in each frame, so it says how far the
  tip of the ink lags behind. It works with the mouse too, which goes
  through the same drawing code as a pen, but then leaves out the tablet
  driver. Not included is the time the compositor and screen take after
  Kritzel painted; for the whole delay, film the screen in slow motion.
  Assumption: event times use the same monotonic clock as GLib, which holds
  for Wayland and Xorg on Linux; values over one second are dropped with a
  warning in the log.

For frame times, use the GTK Inspector instead of a tool of our own: start
Kritzel with `GTK_DEBUG=interactive` and turn on the frame rate display in
the Inspector's *Visual* tab.

## Flatpak

To build and install Kritzel as a Flatpak, as users will get it:

```sh
sudo apt install flatpak-builder
flatpak install --user flathub org.gnome.Sdk//50 org.freedesktop.Sdk.Extension.rust-stable//25.08
flatpak-builder --user --install --force-clean build-flatpak \
    build-aux/flatpak/io.github.datend3nker.Kritzel.yml
flatpak run io.github.datend3nker.Kritzel
```

The manifest has not been tried yet, and the SDK versions above are
assumptions to check against Flathub. It downloads crates while building;
publishing on Flathub needs an offline build.

## Everyday commands

```sh
cargo fmt                                    # format
cargo clippy --all-targets -- -D warnings    # lint
cargo test                                   # test
cargo run                                    # start Kritzel
```

Run all three before every commit, see [CONTRIBUTING.md](../CONTRIBUTING.md).

Translations: how to extract strings and test a language is described in
[po/README.md](../po/README.md).
