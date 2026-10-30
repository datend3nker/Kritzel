# 0006: Linux first, portable core and rendering

- **Status:** accepted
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
  platforms. The pen spike chose **tiny-skia**, see below. Cairo is ruled out because it would tie rendering to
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

## Pen spike result

- **tiny-skia** is the renderer. It is pure Rust, BSD-3-Clause, runs on
  every target platform and needs no GPU stack. `render` has used it from
  the first prototype on; the GTK frontend only copies the finished pixels
  to the screen.
- **vello/wgpu was not prototyped.** tiny-skia's latency was good enough
  that a second, GPU-based renderer (with `wgpu` as a large dependency and
  a GPU requirement on every device) had nothing to fix. If a platform
  ever needs a GPU path, this decision can be reopened with a measurement.
  Roadmap ticket E2.3 therefore ends with one prototype instead of two.
- **Latency** is measured with `KRITZEL_DEBUG=latency` (see
  [development.md](../development.md#debug-tools)): the time from a pen
  event to the end of painting the frame that shows its ink. It does not
  include compositor and screen. Numbers from a real tablet:

  | Device and environment | Median | 95th percentile |
  |---|---|---|
  | _not measured; add a run when one exists_ | | |

  The maintainer judged writing latency as good on native Linux, by feel
  and without measured numbers. Assumption:
  a number above roughly 20 ms at the 95th percentile would be noticeable;
  this threshold is not verified.
