# ADR 0012: A trigram index for Find in Files

- **Status:** accepted (maintainer, 2026-11-23: "Real fix please"). Logged as D-193.
- **Builds on:** D-116 and D-191 (Find in Files), D-117 (watching the project).

## Context

Find in Files had no content index. Every keystroke started a search that re-read every file in the project from disk on one thread and matched line by line. Measured (warm disk cache):

| Project | Files | A search |
|---|---|---|
| This repository | 330, 4.9 MB | 14–26 ms |
| The Cargo registry's sources | 110,490, 2.3 GB | about 5.5 s |

Reading raw bytes with one regex pass per file, on 16 threads, only got the large case to 1.4 s. At that size the cost is opening and reading 110k files, so no scanner can match an IDE that reads only the files that can match. JetBrains IDEs keep a trigram index for this.

## Options

1. **Faster scanning only** (raw bytes, every core): about 4× faster, and still linear in the project's size. The fallback below.
2. **Keep every file's text in memory:** no disk reads, but gigabytes for big projects, and still a full pass per keystroke.
3. **A trigram index** (IntelliJ's; Russ Cox's codesearch): for each 3-byte sequence, the files that contain it. A query becomes the trigrams any match must contain, and only those files are read. A query with nothing to narrow by (`\w+`) reads everything.
4. **A suffix array or a full search engine:** more than Find in Files needs, and much more to build and keep current.

## Decision (maintainer)

**Option 3, with option 1 as its fallback**, in a new platform crate, `oxide-index`. It names no language.

- **Trigrams:** three bytes of a file's text, with ASCII letters lower-cased, as a `u32`. None spans a line break, since matching is line by line. Non-ASCII bytes are kept as they are.
- **Index:** trigram → the ids of the files that contain it, ascending, stored as varint gaps. Built on every core: each thread indexes a contiguous run of files, and the runs' lists are joined in order. Files over 2 MB, binary files and files that aren't text aren't indexed; the search skips them too.
- **Changes:** a changed or new file's trigrams go into an overlay, and its old entries in the base are marked stale. A query asks the base, drops stale and deleted files, and adds the overlay's files that qualify. When the overlay passes 2,000 files (or 5% of the project), it's merged into the base in memory, without re-reading files. Changes come from the project watcher (D-117), so excluded folders stay out.
- **Disk:** one file per project, `trigrams.idx` in the project's state folder. It's written 10 s after changes stop, and when the index stops. On reopening, it's loaded and checked against each file's modification time and size, so only changed files are read again. It isn't used if it was made for another root or other excluded folders. Snapshots without `OXIDE_STATE_DIR` keep the index in memory only.
- **Queries:** the query is parsed with `regex-syntax` (plain text is escaped first) and turned into an AND/OR tree of required trigrams. Each part is described by the exact strings it can match while there are at most 32, else by what it needs. Case-insensitive queries include Unicode case variants (the Kelvin sign for `k`). The result is always a superset of the files that match: the search still matches each candidate's lines.
- **Search:** only candidates are read, plus open editors' text, which is always searched. Reading uses every core, and the matches are sorted by file when the search ends. Until the index is ready, every file is read, on every core.

## Consequences

**Measured, after:**

| | Cargo registry (110,490 files, 2.3 GB) | This repository (337 files) |
|---|---|---|
| Build | 1.6–2.0 s, files already in the OS cache | 23 ms |
| Size | 123 MB of lists in memory; 136 MB on disk | 96 KB on disk (the fixture) |
| Load from disk | 42 ms | — |
| Check against the disk | 0.58 s | — |
| A rare identifier | 2.9 ms (was 5.5 s) | 0.6 ms (was 4 ms) |
| `set_needs_display_in` | 59 ms, 252 candidates (was 5.4 s) | 1.5 ms |
| `fn [a-z]+_damage` | 27 ms (was 5.7 s) | 1.6 ms |

- **Memory:** about 690 MB peak while building the registry. A typical project is a small fraction of that.
- **Cold builds:** a first build from a cold disk will be slower than the times above, which had the files in the OS cache.
- **Staleness:** a change on disk is in the index about 100 ms after the watcher's quiet period. Unsaved editor text is always searched directly.
- **Later:** the index could also answer other text searches (Search Everywhere's text tab, Find Usages' text fallback). An ID index, IntelliJ's identifier index, could sit beside it if word queries need more.
