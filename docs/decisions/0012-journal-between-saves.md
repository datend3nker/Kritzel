# 0012: Journal between saves

- **Status:** proposed
- **Date:** 2026-10-14

## Context

A notebook is one ZIP file (ADR 0007, ADR 0008). Kritzel wrote the whole
file one second after a change, on the main thread. With attached PDFs
of many megabytes, every save copied them again and stalled the pen while
writing. Saving less often would lose more after a crash.

## Decision

- **Save in the background.** The main thread only takes a snapshot of the
  pages (PDFs are shared, not copied) and draws the library preview;
  another thread writes the file. Each snapshot has a growing number, the
  generation, stored in the file. Writes of one file take turns, and a
  snapshot older than the last one written is dropped.
- **Journal between saves.** Every change, undo and redo is appended at
  once to a hidden file next to the notebook,
  `.Name.kritzel.journal-<generation>`: the generation it continues, then
  one record per step (length, CRC-32, CBOR). Appending costs only the
  step's own bytes. The data goes to the operating system right away but
  is not forced to disk (`fsync`), so a Kritzel crash loses nothing, a
  power cut at most the last seconds.
- **Whole saves are rare:** 30 seconds after a change, and when leaving
  the notebook or closing the window. A save starts the next journal and
  removes the older ones once the file is on disk. If the journal cannot
  be written, the notebook is saved one second after a change, as before.
- **Opening replays the journals** that continue the file's generation, one
  after another. This also brings back the undo history of the steps
  since the last save. A record cut off by a crash is skipped. Steps are
  untrusted: one that does not fit the document stops the replay with a
  message, keeping what was replayed so far.

## Alternatives

- **Only the background save:** no stalls, but every save still writes all
  PDFs, once per second while writing.
- **SQLite instead of ZIP:** stores only changes by design, but replaces
  ADR 0008 and makes the file harder to sync and inspect.
- **A folder per notebook, one file per page:** writes only changed pages,
  but replaces ADR 0007.

## Consequences

- Writing never waits for the disk; large PDFs cost only every 30 seconds.
- While a notebook is open, and after a crash, a hidden journal lies next
  to it. Sync tools see it; Kritzel ignores journals that do not continue
  the file, so a stale one never applies twice.
- The undo history survives a crash, but not a normal close: closing saves
  the whole file and removes the journal.
- The library preview updates with each whole save, not after every
  stroke.
