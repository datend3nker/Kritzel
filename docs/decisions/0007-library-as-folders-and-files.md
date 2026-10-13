# 0007: Library as folders and files

- **Status:** proposed
- **Date:** 2026-10-12

## Context

Kritzel should organize notes like GoodNotes: a library of folders and
notebooks (see [ui.md](../ui.md#library)). GoodNotes keeps its library inside
the app; notes leave it only through export.

Linux users expect their data in files they can see, back up and sync with
tools like Nextcloud or Syncthing. Kritzel should not lock notes in.

## Decision

- The library is a **folder on disk**, by default `Kritzel` in the user's
  documents folder (XDG `DOCUMENTS` directory).
- Every folder in the library is a **real folder**, every notebook **one
  file** in the native format (extension decided in E4).
- The library view shows what is on disk; there is **no separate index or
  database**. Sorting uses file names and modification times.
- Data needed to show a notebook tile, such as the first-page thumbnail, is
  stored **inside the notebook file**, so there are no side files to keep in
  sync.
- Files Kritzel does not recognize are ignored, never changed or deleted.
- Deleting moves files and folders to the **system trash**.
- Changes made outside Kritzel (file manager, sync tools) are picked up by
  watching the folder.

## Alternatives

- **App-managed library** (own data directory or database, like GoodNotes):
  faster thumbnails and room for tags or a manual order, but notes are
  locked into the app and backup and sync need extra work.
- **Folders on disk plus an index file:** allows a manual order and cached
  thumbnails, but the index can get out of sync with the files, especially
  with sync tools.

## Consequences

- Notes are portable: copying the folder is a complete backup.
- The native format has to be a single file. This matters for E4.1: SQLite
  in WAL mode writes side files (`-wal`, `-shm`) next to the database.
- Notebook files must be written atomically (write a new file, then
  rename), otherwise a sync tool can pick up a half-written file.
- Without an index, there is no manual order of tiles and no tags. Both can
  be added later with a new ADR if needed.
- Listing a large library reads every notebook's thumbnail; this may need a
  cache later. *Not measured yet.*
- Choosing a different library location is not planned yet.
