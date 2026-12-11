# Decisions

Every non-trivial decision made while building OxIDE is a file here: what was decided, why, and when to revisit it. Big, hard-to-reverse choices (product direction, licensing, platforms, anything user-visible) are ADRs in [`../adr/`](../adr/) instead, and the maintainers decide them.

What the decisions add up to, the rules and designs that hold today, is in the contribution guides in [`../contributing/`](../contributing/README.md). Read those first; come here for one decision's full reasoning.

## One decision, one file

- **Name it `D-<unix epoch>.md`**, the epoch in seconds from `date +%s` when you write it, e.g. `D-1797012660.md`. The file name is the decision's id, so it is unique without coordination: parallel pull requests never take the same number and never conflict. (It keeps the `D-` capital the old log's ids had, an exception to the lowercase rule for `docs/`.)
- **Start from [`template.md`](template.md):** copy it, fill in the front matter (`id` must match the file name) and the sections, delete what doesn't apply.
- **Cite it by its id**, `D-1797012660`, in code comments, docs, pull requests and other decisions, as the old `D-NNN` numbers are cited.
- **Mark who decided:** `decided-by: maintainer` when a maintainer made the call or answered the question; `contributor` when you picked a sensible default and kept going.
- **One decision per file.** A pull request that makes three decisions adds three files and lists them in its **Decisions** section.

## Changing a decision

- **Superseding is a new decision,** never a rewrite of the old one. The new file lists the old id in `supersedes`, and the old file's `status` becomes `superseded by D-…`: the only edit an accepted decision ever gets.
- **Keep the guides current:** a decision that adds or changes a rule also updates its guide in [`../contributing/`](../contributing/README.md) in the same pull request, citing the new id.

## The old log

Until December 2026 decisions were numbered `D-001` to `D-1164` in one append-only `docs/decisions.md`. Its content was collated into the guides in [`../contributing/`](../contributing/README.md) and the log removed; each guide cites the old numbers its rules come from, so an old `D-NNN` in a comment is found by searching `docs/contributing/` for it. The full text of every old entry is in git history: `git show e6c7cf98:docs/decisions.md`.
