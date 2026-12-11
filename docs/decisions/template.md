---
id: D-0000000000
title: One line saying what was decided
date: YYYY-MM-DD
decided-by: contributor
status: accepted
area: process
supersedes: []
related: []
---

<!--
Copy this file to docs/decisions/D-<unix epoch>.md, with the epoch from `date +%s`
at the moment you write it, and put the same id in `id:` above. One decision per
file. How it all works: docs/decisions/README.md.

- decided-by: `maintainer` when a maintainer made the call (or answered your
  question), `contributor` when you chose a sensible default while working.
- status: `accepted`. When a later decision replaces this one, that one lists
  this id in its `supersedes`, and this line becomes `superseded by D-…`
  (the only edit an accepted decision ever gets). An old D-NNN from the log
  has no file: list it in `supersedes` and update its guide instead.
- area: the guide in docs/contributing/ it belongs to: process,
  licensing-dependencies, build-release, rendering, ui-framework,
  input-and-platform, editor, workbench, core-language-servers, languages (or
  languages-<name> where a language has its own guide), vcs, run-debug-test,
  agents-ai, plugins, performance-verification: the guide's file name
  without `.md`.
- supersedes / related: decision ids (`D-…`, old `D-NNN` too) and ADRs
  (`ADR 0021`).

Write it for someone reading it a year from now who wasn't there. American
English, plain words. Delete this comment and any section that doesn't apply
(Context, Decision and Why are always needed).
-->

## Context

What needed deciding, and why now: the problem, the constraint, what the
reference (RustRover, IntelliJ) does. A short paragraph.

## Decision

What was decided, stated as the rule or design that now holds. Name the
types, files, settings, keys and numbers a contributor will need.

## Why

The reasons, and the options turned down with why each lost.

## Measured

Numbers before and after for anything performance-sensitive: what was
measured, on what machine, how. Say what you couldn't measure and why.

## Revisit when

What would make this worth deciding again (a dependency reaching 1.0, a
platform gaining an API, a budget being missed).
