---
name: update-changelog
description: Check or rewrite the notes at the top of OxIDE's GitHub releases, which the website's changelog shows, and list what the documentation still doesn't cover. Use when a release's notes are missing or wrong, or when asked to update the changelog or release notes.
---

# Update the changelog

Each release's run has a model write its notes, at the top of the GitHub release between two `<!-- changelog -->` marks. The website reads them from there. This is for when they're missing or need work. Commands here are from the repository's root.

## 1. See what's there

```sh
python3 site/.claude/skills/update-changelog/scripts/releases.py              # releases with no notes
python3 site/.claude/skills/update-changelog/scripts/releases.py --all        # every release
python3 site/.claude/skills/update-changelog/scripts/releases.py --pr 212 213 # those pull requests, in full
```

Each pull request is marked with the documentation pages it changed, or `internal?` when its title says users won't see it. Read the description when a title is vague. If it has none, read its commits: `git fetch --tags`, then `git log v0.2.1..v0.2.2`.

## 2. Write the notes

The rules are the model's: [`xtask/src/changelog_prompt.md`](../../../../xtask/src/changelog_prompt.md), but as Markdown rather than JSON: the summary as a paragraph, then `### New`, `### Improved` and `### Fixed`, each with a `- ` list, leaving out empty ones. Releases up to 0.3.14 are in `site/src/lib/changelog.ts` instead.

Show the user the text and ask before changing a release: it's public at once, and the website is published again. Then put it between the marks (copy them from another release), keeping the rest of the body: `gh release edit TAG --notes-file FILE`.

To have the model try again, run the **Release Notes** workflow with the tag. It only shows its answer unless told otherwise.

## 3. Report

Say which releases changed, and anything the user should know:

- **Documentation gaps.** For each user-facing pull request marked `docs: none`, check whether a page already covers it, and list those that don't. The pages are in the crates, not in `site/`. Write them only if asked.
- **The download.** The script marks releases with no disk image; say so. If the newest has no website data (`npm run content` fails), the Website Data workflow makes it.
