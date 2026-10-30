# 0008: Native format as ZIP with CBOR

- **Status:** proposed
- **Date:** 2026-10-13

## Context

Kritzel needs its own file format ([ADR 0003](0003-native-format-rnote-as-adapter.md)).
The library keeps every notebook as one file in a normal folder
([ADR 0007](0007-library-as-folders-and-files.md)), which sync tools like
Nextcloud or Syncthing copy as it is. So:

- A notebook must be **one file**, with no side files.
- A sync tool must never see a **half-written** file.
- Later the file holds more than strokes: images (roadmap E15), page
  previews for the library (E5.7), text boxes (E9).
- Data that is not recorded while writing cannot be added later. Ink
  replay and syncing ink with audio need the time of every pen sample.

## Decision

- A notebook is a **ZIP file** with the extension `.kritzel`.
- Its first entry is `mimetype`, stored uncompressed, containing
  `application/x-kritzel`, as in OpenDocument files. It identifies the file
  without unpacking it.
- The document is the entry `document.cbor`: [CBOR](https://cbor.io/)
  holding a format version and the pages with their strokes. Later entries
  (images, previews) sit next to it. `pages.cbor` lists each page's id and
  tags, so the library can find pages by tag and link target without
  reading whole notebooks; older files without it are opened for that.
- The file layout is defined by its own types in the `io` crate, not by the
  document model in `core`, so the model can change without changing the
  format by accident.
- Every stroke records when it was started, and every point how many
  milliseconds after the start it was sampled.
- Saving writes a new file next to the old one and renames it over the old
  one, so the file on disk is always complete.
- A file with a newer format version than Kritzel knows is refused with a
  clear error instead of being read partly.

Stable page IDs, needed for links between pages (E14), are not part of
version 1. They can be assigned when an older file is first opened, so
nothing is lost by adding them later.

Libraries (all licensed under GPL-3.0-compatible licenses): `zip` (MIT),
`ciborium` (Apache-2.0), `serde` (MIT or Apache-2.0).

## Alternatives

- **SQLite:** saves small changes without rewriting the file. In WAL mode
  it keeps side files (`-wal`, `-shm`), which sync tools copy separately;
  without WAL, writes are slower and a sync tool can still catch the file
  mid-write. Harder to inspect and to fuzz.
- **JSON (like Rnote's gzip-compressed JSON):** readable, but large and
  slow for many points, and binary data like images needs base64.
- **A folder per notebook:** easy to write piece by piece, but the library
  should show one file per notebook, and sync tools may copy a folder in an
  inconsistent state.

## Consequences

- Every save rewrites the whole file. For long notebooks this may become
  slow; *not measured yet*. Saving can move off the UI thread if needed.
- Old versions of the format have to stay readable; each change bumps the
  version and adds a migration (E4.3).
- The reader parses untrusted files, so it must be fuzzed (E4.4).
