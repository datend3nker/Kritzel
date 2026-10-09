# 0004: Translations with gettext

- **Status:** proposed
- **Date:** 2026-10-09

## Context

Kritzel should be easy to translate. Adding translation support later means
hunting down every hard-coded string, so the mechanism has to be in place from
the first user-visible text.

## Decision

- Use **gettext** via the `gettext-rs` crate, the standard for GTK apps.
- All user-visible strings are wrapped from the start: `gettext("…")` in Rust,
  `translatable="yes"` in GTK UI files.
- Translations live as `.po` files in `po/` at the repository root, one file
  per language, with a `.pot` template generated from the sources.
- **Only `app-gtk` produces user-visible text.** Domain crates return typed
  errors and enums; `app-gtk` turns them into translated messages. The core
  stays free of gettext and of any language.

## Alternatives

- **Fluent (`fluent-rs`):** handles plurals and grammar more elegantly, but
  GTK UI files have no built-in support for it, so two systems would be
  needed.
- **Strings in code, translate later:** cheap now, expensive later.

## Consequences

- Translators can use standard tools (Poedit, Weblate) without knowing Rust.
- Adding a language means adding a `.po` file; no code changes.
- A build step has to extract strings and compile `.mo` files (set up together
  with `app-gtk`).
