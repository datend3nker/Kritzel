# Kritzel

Handwritten notes on Linux, written in Rust.

Kritzel is a note-taking app for pen input (pressure and tilt), with Markdown
text boxes, PDF annotation and compatibility with
[Rnote](https://github.com/flxzt/rnote). Handwriting and formula recognition
are planned for later.

> **Status:** early development. Kritzel opens a library of folders and
> notebooks in `Documents/Kritzel`. Notebooks are saved automatically; you
> can write with pen and highlighter, erase, select with the lasso and undo,
> add Markdown text boxes, import PDFs to write on, import Rnote files and
> export notebooks as PDF or Rnote file. The file format may still change. See the [roadmap](docs/roadmap.md).

To build and run Kritzel, follow [docs/development.md](docs/development.md),
then run `cargo run`.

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
| Library with folders and notebooks, like GoodNotes | planned |
| Load and annotate PDFs | planned |
| Native file format | planned |
| Rnote import / export | planned |
| Markdown text boxes | planned |
| Formula recognition | planned |
| Handwriting recognition | planned |

## Documentation

- [Development setup](docs/development.md): get Ubuntu ready to build Kritzel
- [Architecture](docs/architecture.md): workspace layout and ground rules
- [User interface](docs/ui.md): library and notebook views, modeled on GoodNotes
- [Roadmap](docs/roadmap.md): order of work
- [Decisions](docs/decisions/): why things are built the way they are (ADRs)
- [Contributing](CONTRIBUTING.md): commits, code style, documentation
- [AGENTS.md](AGENTS.md): rules for AI agents working in this repo

## Contributing

Contributions are welcome, and so are questions: ask them in
[Discussions](https://github.com/datend3nker/Kritzel/discussions). New here?
Look for issues labeled
[`good first issue`](https://github.com/datend3nker/Kritzel/labels/good%20first%20issue).

Kritzel is built **with AI, for people**: using AI tools is fine, but you are
responsible for what you submit.

- You must understand every line you contribute and be able to explain it.
- Fully automated or agentic contributions (PRs, issues or comments from bots
  or agents without a human in the loop) are not accepted.
- Vibe-coded changes you have not reviewed yourself are not accepted.
- Issues, pull requests and comments are written by you. Translation tools
  are fine; nobody is judged for grammar, spelling or language.

Details on commits, code style and the AI policy are in
[CONTRIBUTING.md](CONTRIBUTING.md). Everyone taking part follows the
[Code of Conduct](CODE_OF_CONDUCT.md). Security problems are reported
privately, see [SECURITY.md](SECURITY.md).

## License

Kritzel is free software under the
[GNU General Public License v3.0 or later](LICENSE). Anyone may use, change
and share it. Modified versions must stay open under the same license. See
[ADR 0005](docs/decisions/0005-license-gpl-3.0.md) for the reasoning.
