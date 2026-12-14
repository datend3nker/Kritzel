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

Kritzel builds on Windows from the same code, with GTK from
[MSYS2](https://www.msys2.org/). *Only tested in CI so far.*

1. Install MSYS2 and open the **UCRT64** shell.
2. Install the libraries and tools CI uses, see the `windows` job in
   `.github/workflows/ci.yml`.
3. Install Rust with rustup for the GNU host:
   `rustup set default-host x86_64-pc-windows-gnu`, then `rustup toolchain install`
   in the repository.
4. `cargo run` as on Linux.

For an installer, run `build-aux/windows/bundle.sh` in the UCRT64 shell. It
builds a release and collects it with the GTK files it needs in `dist/`.
Then build the installer with [Inno Setup](https://jrsoftware.org/isinfo.php):
`iscc build-aux/windows/kritzel.iss`, which writes `dist-installer/`. CI
does both and keeps the installer as the artifact `kritzel-windows-setup`
of every run.

For the Microsoft Store, `build-aux/windows/msix.sh VERSION` packs `dist/`
into `dist-msix/kritzel-VERSION.msix` with `AppxManifest.xml`, whose
identity comes from Partner Center. The package is unsigned; the Store
signs it on upload. The release workflow attaches it to every release.

To submit a release to the Store, run the `Store` workflow by hand
(`.github/workflows/store.yml`) with the release tag. One-time setup:

1. Make the first submission by hand in Partner Center (listing, age
   rating, pricing, [how](https://learn.microsoft.com/windows/apps/publish/publish-your-app/msix/create-app-submission)).
   The `msstore` CLI cannot create the listing.
2. Create a Microsoft Entra application for the Store API and add it
   to Partner Center (Account settings, Users, Microsoft Entra applications).
3. In the repository add the secrets `AZURE_AD_TENANT_ID`,
   `AZURE_AD_APPLICATION_CLIENT_ID`, `AZURE_AD_APPLICATION_SECRET` and
   `SELLER_ID`, and the variable `STORE_PRODUCT_ID`.

Each submission needs a higher MSIX version than the last one. `msix.sh`
drops the `-beta.N` suffix, so `0.1.0-beta.1` and `0.1.0-beta.2` both become
`0.1.0.0` and the Store refuses the second one. Raise the version in
`Cargo.toml` for every upload until this is solved.

The `Store` workflow puts the "what's new" text of the English listing in
the submission from the release notes in
`data/io.github.datend3nker.Kritzel.metainfo.xml`, so keep that `<release>`
entry descriptive. German release notes are not filled automatically; add
them by hand in Partner Center if you want them.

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
motion events GTK merged into this one since the last frame. The canvas
handles them as motion events of their own, before the current one, so strokes
keep the points in between.

A mouse can draw too, so the canvas can be tried without a pen. It has no
pressure axis and always draws at full width. Fingers on a touch screen
never draw; they scroll the pages, and two fingers zoom. Without a touch
screen, hold Ctrl and turn the scroll wheel to zoom.

## Logs and debug report

Kritzel writes its log to `~/.local/state/kritzel/kritzel.log` (or
`$XDG_STATE_HOME/kritzel/`; on Windows `%LOCALAPPDATA%\kritzel\`). On start, the previous log is kept as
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

## What CI runs

CI minutes are billed, so a pull request only runs `check` (format, clippy,
tests, metadata), and so does `main`. The slow `flatpak` and `windows` jobs
only run when you put the label `full-ci` on a pull request or start the
workflow by hand in the Actions tab, for example for changes to `app-gtk`,
`build-aux/` or to dependencies that GTK-related code uses. The Flatpak is
also built every night and for every release. A new push to a pull request
stops its older run.

Because of this, run the checks locally before you open a pull request:
`cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.
If your change could break the Flatpak or Windows build, build that locally
too (see below) or ask a maintainer to add `full-ci`.

## Nightly build

`main` only gets pull requests that pass CI. The workflow `nightly.yml` builds
the Flatpak from `main` every night and attaches it to the pre-release
`nightly`, so the newest state can be used without building it. Versions you
should rely on are the tags `v0.x`.

## Releasing a version

A version is a tag `v<version>` on `main`, for example `v0.1.0-alpha.1`
(tags with a hyphen are pre-releases). Steps:

1. Set `version` in the workspace `Cargo.toml` and add a `<release>` to
   `data/io.github.datend3nker.Kritzel.metainfo.xml`, in a pull request.
2. After it is merged, tag the merge commit and push the tag.

The workflow `release.yml` then checks that the tag matches `Cargo.toml`,
builds the Flatpak and the Windows installer and attaches both to a GitHub
release. It has not run yet; the first run may need fixes.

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
