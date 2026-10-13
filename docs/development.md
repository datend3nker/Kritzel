# Development setup

How to get a machine ready to build Kritzel. Tested on **Ubuntu 26.04 LTS**.

## Ubuntu

Install the build tools, the GTK4 and libadwaita development files, gettext
for translations, and `rustup` to manage the Rust toolchain:

```sh
sudo apt update
sudo apt install build-essential pkg-config git gettext \
    libgtk-4-dev libadwaita-1-dev rustup
rustup default stable
rustup component add rustfmt clippy
```

Check that everything is found:

```sh
cargo --version
pkg-config --modversion gtk4 libadwaita-1
msgfmt --version | head -1
```

## Pen input and WSL

Kritzel is built around pen input. Under WSL2 (WSLg) GTK apps run, but tablet
pressure and tilt may not be passed through. *Not verified yet.* For work on
input and latency, use a native Linux installation with a real pen device.

## Everyday commands

```sh
cargo fmt                                    # format
cargo clippy --all-targets -- -D warnings    # lint
cargo test                                   # test
```

Run all three before every commit, see [CONTRIBUTING.md](../CONTRIBUTING.md).

## Dependency updates

Dependabot opens pull requests for new versions of Cargo crates and GitHub
Actions once a week (`.github/dependabot.yml`). Minor and patch updates come
bundled in one pull request, major updates one at a time. Before merging,
check that CI passes and that no updated crate changed to a license that is
not compatible with GPL-3.0.
