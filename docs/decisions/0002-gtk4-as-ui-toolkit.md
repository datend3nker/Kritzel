# 0002: GTK4 as UI toolkit

- **Status:** proposed (to be verified in the pen spike)
- **Date:** 2026-10-09

## Context

Kritzel needs reliable pen input on Linux with pressure, tilt and eraser, plus
text input with IME support.

## Decision

GTK4 with libadwaita via `gtk4-rs`, possibly with relm4.

## Alternatives

- **egui, iced, Slint:** quicker start, but pen and IME support are probably
  weaker. Test with a real device before deciding.
- **Tauri:** pointer events with tilt work well, but the UI would be web code
  instead of Rust.

## Consequences

- Tablet events via `GdkDeviceTool` and axes; Rnote shows it works.
- Usually smooth on Wayland, more device-dependent on X11.
- A different frontend stays possible because the core knows nothing about
  GTK.
