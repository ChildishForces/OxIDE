# ADR 0029: The website lives in this repository

- **Status:** accepted (maintainer, 2026-12-30, D-1798655997).
- **Builds on:** `oxide docs export` (D-1044), the release workflow (D-1110).

## Context

OxIDE's website offers the download and the documentation. It was a repository of its own, `OxIDE-site`, filled by hand from a checkout of this one: a script exported the documentation, another read a disk image for its version, size and SHA-256, and both results were committed there.

- **It fell behind.** With 16 releases in 16 days, it offered 0.3.14 when 0.3.15 was out.
- **It held copies.** All 144 of its documentation pictures (26 MB) were the same bytes as this repository's.
- **It depends on this repository's code.** It reads the export's JSON, so a change to that needed a pull request in each.

## Options

- **A. Move it here, fed by each release (chosen).** One pull request can change the export and the site. The release's own run makes what the site shows.
- B. Keep it apart and have each release trigger it. That needs a token able to write to another repository, held by the release's run, and paired pull requests stay.
- C. Keep it as it was. Every release needs someone to update it.

## Decision

- The site is in `site/`, with its own Cargo workspace, toolchain and npm packages. The root workspace excludes it, and nothing in the app's build reads it.
- What it shows of a release isn't committed. A job after the DMG's makes `website-data.tar.gz` from the disk image people download, and attaches it to the release. The site is built from the newest release's.
- The disk image is served by GitHub Releases.
- Its files were copied without their history, which stays in `OxIDE-site`.

## What it costs

- **JavaScript in a Rust repository.** "No JavaScript" is about the app: `site/` ships nothing in it, as `servers/` (Kotlin) and `apps/ios` (Swift) are kept apart by folder.
- **The site on `main` meets the last release's data, not `main`'s.** Changing the export's format takes care: the site must read the old one until a release has the new.
- **Each release carries 24 MB more,** in a file that isn't for people to download.
- Site-only pull requests need leaving out of the app's slow checks and its release notes.

## Not decided

The host and the domain. The updates' feeds need a static host too (ADR 0024), and one could serve both. Until then the built site is a workflow artifact.

## Revisit when

The site needs contributors or permissions of its own, or its checks slow the app's down.
