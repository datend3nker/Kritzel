# Development setup

How to get a machine ready to build Kritzel. Tested on **Ubuntu 26.04 LTS**.

## Ubuntu

Install the build tools, the GTK4 and libadwaita development files, gettext
for translations, and `rustup` to manage the Rust toolchain:

```sh
sudo apt update
sudo apt install build-essential pkg-config git gettext \
    libgtk-4-dev libadwaita-1-dev rustup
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

## Dependency updates

Dependabot opens pull requests for new versions of Cargo crates and GitHub
Actions once a week (`.github/dependabot.yml`). Minor and patch updates come
bundled in one pull request, major updates one at a time. Before merging,
check that CI passes and that no updated crate changed to a license that is
not compatible with GPL-3.0.

Translations: how to extract strings and test a language is described in
[po/README.md](../po/README.md).
