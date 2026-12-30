---
name: update-changelog
description: Bring the website's changelog (site/src/lib/changelog.ts) up to date with OxIDE's GitHub releases, rewriting their pull request titles as readable New, Improved and Fixed notes, and list what the documentation still doesn't cover. Use when OxIDE has a new release, or when asked to update the changelog or release notes.
---

# Update the changelog

GitHub's release notes are lists of pull request titles, written for contributors. The changelog says the same to the people who use OxIDE.

Paths and commands here are from `site/`.

## 1. See what's missing

```sh
python3 .claude/skills/update-changelog/scripts/releases.py
```

This prints each release the changelog doesn't have, with its date and its pull requests. Each is marked with the documentation pages it changed, or `internal?` when its title says users won't see it (`ci`, `test`, `refactor`…).

## 2. Find out what each change means

Titles are often enough. Read the description when one is vague, or you'd be guessing at what the user sees:

```sh
python3 .claude/skills/update-changelog/scripts/releases.py --pr 212 213
```

If a pull request has no description, read its commits: `git fetch --tags`, then `git log v0.2.1..v0.2.2`.

Glance at the `internal?` ones too. A `refactor` or `build` sometimes changes something people notice, and a `feat` sometimes doesn't.

## 3. Write the entries

Add them to the top of `CHANGELOG` in `src/lib/changelog.ts`, newest first, one for every release, even small ones. Leave existing entries as they are.

- **`version`** without the `v`; **`date`** is the day it was published; **`channel`** as in the entry before it, unless told otherwise.
- **`summary`**: one to three sentences on what the release is about, with the biggest change first.
- **`changes`**: `New`, `Improved` and `Fixed`, in that order, leaving out empty ones.

Each item:

- **Says what someone can do now, or what no longer goes wrong**, not how it was done. No pull request or decision numbers, crate names or internal terms.
  - Title: `fix(vcs): the blame hint credits who wrote a line, not who renamed the file`
  - Item: `Blame credits whoever wrote a line, not whoever renamed the file.`
- **Is one or two plain sentences**, naming menus and settings as the app does: `Settings ▸ Editor ▸ General`.
- **Stands for a whole change.** Merge pull requests that built one feature together. If a release both adds something and fixes it, list only the feature.
- **Claims only what the pull request supports.** If a change is limited to one language, system or device, say so.
- **Covers what users see.** Leave out CI, tests, refactors, design documents and tooling. If nothing is left, say in the summary that it's a maintenance release, with no `changes`.

Say "the iPhone app" for the companion, and group its changes when a release has many.

## 4. Check

```sh
npm run typecheck && npm run lint
python3 .claude/skills/update-changelog/scripts/releases.py   # "The changelog has every release."
```

If `npm run dev` is already running, look at `/changelog` there. Don't start a second one: it takes over the first one's port.

## 5. Report

Say which releases were added, and anything the user should know:

- **Documentation gaps.** For each user-facing pull request marked `docs: none`, check whether a page already covers it, and list those that don't. The pages are in the crates, not in `site/`. List the gaps; write the pages only if asked.
- **The download.** The site offers the newest release's disk image, from the `website-data.tar.gz` its run attaches. The script marks releases with no disk image; say so, and if the newest has no website data (`npm run content` fails), the Website Data workflow makes it.
