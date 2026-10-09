# Kritzel

Handwritten notes on Linux, written in Rust.

Kritzel is a note-taking app for pen input (pressure and tilt), with Markdown
text boxes, PDF annotation and compatibility with
[Rnote](https://github.com/flxzt/rnote). Handwriting and formula recognition
are planned for later.

> **Status:** planning. There is no code yet. The next step is a prototype for
> pen input and latency, see the [roadmap](docs/roadmap.md).

## Goals

- **Writing feels immediate.** Low latency comes before features.
- **Readable code.** The project is built with AI assistance but is meant for
  humans. Every commit should make sense on its own.
- **A core without UI.** Document model, file formats and recognition know
  nothing about GTK.
- **Easy to translate.** Every user-visible string goes through gettext from
  day one.

## Planned features

| Feature | State |
|---|---|
| Pen with pressure and tilt | planned |
| Load and annotate PDFs | planned |
| Native file format | planned |
| Rnote import / export | planned |
| Markdown text boxes | planned |
| Formula recognition | planned |
| Handwriting recognition | planned |

## Documentation

- [Architecture](docs/architecture.md): workspace layout and ground rules
- [Roadmap](docs/roadmap.md): order of work
- [Decisions](docs/decisions/): why things are built the way they are (ADRs)
- [Contributing](CONTRIBUTING.md): commits, code style, documentation
- [AGENTS.md](AGENTS.md): rules for AI agents working in this repo

## License

Kritzel is free software under the
[GNU General Public License v3.0 or later](LICENSE). Anyone may use, change
and share it. Modified versions must stay open under the same license. See
[ADR 0005](docs/decisions/0005-license-gpl-3.0.md) for the reasoning.
