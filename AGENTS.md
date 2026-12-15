# AGENTS.md

Rules for AI agents (Claude Code, Codex, Copilot, etc.) working in this repo.
The same rules apply to humans, see [CONTRIBUTING.md](CONTRIBUTING.md).

## The project in one sentence

Kritzel is a pen-input note-taking app for Linux, written in Rust with GTK4.
State and plan: [README](README.md), [architecture](docs/architecture.md),
[roadmap](docs/roadmap.md).

## Top rule: stay understandable

The code is written with AI but read and maintained by humans. Readability
beats brevity and cleverness.

## You work for a human

Every contribution is submitted by a human who is responsible for it (see the
[AI policy](CONTRIBUTING.md#ai-assisted-contributions)). So:

- Never open pull requests, issues or comments on your own.
- Do not write issue, pull request or review text for your human to post.
  Translating text they wrote themselves is fine. The one exception is
  CodeRabbit, the automatic review bot configured in `.coderabbit.yaml`. A
  human-written review still follows it.
- Write code your human can follow: small steps, clear names, explain
  non-obvious decisions in the conversation and in comments.
- When in doubt, ask instead of guessing.

## How to work

- **Small commits with one intent.** Format and rules in
  [CONTRIBUTING.md](CONTRIBUTING.md#commits). Three clear commits are better
  than one that mixes everything.
- **Setup:** [docs/development.md](docs/development.md).
- **Before committing:** `cargo fmt`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`. Do not create a commit that does not build.
- **Build only what the task asks for.** No crates, traits, configuration or
  features in advance.
- **Docs in the same commit as the code.** If the architecture changes, update
  `docs/architecture.md`. For a larger decision, add an ADR in
  `docs/decisions/` (template `0000-template.md`).
- **Be open about uncertainty.** Mark anything not verified (library version,
  format detail, device behavior) as an assumption.

## Architecture rules

- Only `app-gtk` may depend on GTK, Cairo, Pango or other platform-specific
  libraries. Rendering and text layout stay portable.
- `core` depends on no other workspace crate.
- Recognition results are suggestions, never silent changes to the document.
- Every user-visible string goes through gettext (`gettext("…")` in Rust,
  `translatable="yes"` in UI files). Only `app-gtk` produces user-visible
  text; other crates return typed errors and enums.
- Kritzel is `GPL-3.0-or-later`. Only add dependencies or copy code under
  GPL-3.0-compatible licenses, and keep copyright notices of copied code.

## Language

English for code, comments, commits and documentation. User-facing text is
written in English in the source and translated via `po/`.
