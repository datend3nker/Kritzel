# 0006: Linux first, portable core and rendering

- **Status:** proposed
- **Date:** 2026-10-09

## Context

Kritzel starts on Linux with GTK4 ([ADR 0002](0002-gtk4-as-ui-toolkit.md)).
Windows, Android tablets and the iPad would be welcome later. The effort
differs a lot per platform (not verified in practice yet):

| Platform | Effort | Main reason |
|---|---|---|
| Windows | medium | GTK4 and libadwaita run there; Rnote ships Windows builds. Work is mostly packaging. Pen support via Windows Ink is probably weaker than on Wayland. |
| macOS | medium | GTK4 runs; tablet support is thinner, packaging and notarization needed. |
| Android | hard | GTK4 does not run on Android, so a second frontend is needed. The stylus API is good (pressure, tilt, low-latency front-buffer rendering). GPL is fine on F-Droid and Google Play. |
| iPad | very hard | GTK4 does not run on iOS, so a second frontend is needed. GPL-3.0 is widely considered incompatible with App Store terms; without a license change only alternative EU marketplaces remain. |

## Decision

- **Linux first.** Windows is the next realistic platform, Android a later
  option. The iPad is out of scope while Kritzel is GPL-licensed.
- **Everything below the UI stays portable.** Besides `app-gtk`, no crate
  may depend on GTK, Cairo, Pango or other platform-specific libraries.
- **Rendering is portable.** `render` uses a backend that runs on all target
  platforms (candidates: vello/wgpu, tiny-skia, Skia). The pen spike picks
  one based on latency. Cairo is ruled out because it would tie rendering to
  the GTK stack.
- **Translations stay reusable.** The `.po` files from
  [ADR 0004](0004-translations-with-gettext.md) can be read by a pure-Rust
  reader on platforms without system gettext.

## Alternatives

- **A cross-platform Rust UI toolkit from the start (Slint, iced, egui):**
  one frontend for every platform, but pen and IME support are the biggest
  risk on Linux, which is the platform that matters first.
- **Rendering via Cairo/GTK:** simplest on Linux, but every further platform
  would need its own renderer.

## Consequences

- A new platform needs a new frontend, not a new core or renderer.
- Text layout for Markdown boxes cannot use Pango in shared code; it needs a
  portable library such as `cosmic-text` or `parley`.
- Choosing a portable renderer may cost some convenience on Linux, where
  GTK would offer Cairo for free.
