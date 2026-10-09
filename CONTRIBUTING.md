# Contributing

Kritzel should stay understandable for humans, even though much of the code is
written with AI assistance. These rules apply to every contribution, from
humans and agents alike.

## Commits

**One commit, one intent.** Someone reading `git log` should understand what
was added and why without opening the diff.

- Format: [Conventional Commits](https://www.conventionalcommits.org/)
  - `feat:` new behavior
  - `fix:` bug fix
  - `refactor:` restructuring without behavior change
  - `docs:` documentation only
  - `test:` tests only
  - `build:` dependencies, Cargo, CI
  - `chore:` anything else that does not affect behavior
- Optional scope: `feat(ink): derive stroke width from pen pressure`
- Subject line in the imperative mood, at most 72 characters.
- The body explains **why**, not what. The what is in the diff.
- Never mix refactoring and behavior changes in one commit.
- Every commit builds and passes the tests (`cargo test`), so `git bisect`
  works.
- AI-generated commits carry a `Co-Authored-By:` trailer.

Example:

```
feat(ink): derive stroke width from pen pressure

A linear mapping looked too thin at light pressure. A gamma curve of
0.6 matches the feel of Rnote and Xournal++.
```

## Code

- `cargo fmt` and `cargo clippy` without warnings.
- Every crate has a module comment (`//!`) that describes its job in a few
  sentences.
- Public types and functions have doc comments (`///`).
- Comments explain why. The code itself should show what it does.
- No abstractions in advance: a trait is introduced when the second
  implementation exists, not before.

## Language

English for code, comments, commits and documentation.

## Documentation

- When the architecture changes, `docs/architecture.md` changes in the same
  commit.
- Larger decisions (library, format, structure) get an ADR in
  `docs/decisions/`. Template: [`0000-template.md`](docs/decisions/0000-template.md).
