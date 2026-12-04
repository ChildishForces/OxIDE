---
id: coverage
title: Code coverage
group: Run and debug
order: 65
summary: Running a configuration with coverage, coverage suites, the Coverage tool window and the editor's coverage bars.
---
Code coverage shows which lines of your code a run went through, as in IntelliJ. A language's tooling says how to measure it; configurations it can measure offer **Run with Coverage**.

## Run with coverage

- **The selected configuration:** {{action:run.runWithCoverage}} (**Run ▸ Run with Coverage**), or the ▶ at the caret when none is selected.
- **From the gutter:** click a ▶ and choose **Run '…' with Coverage**.
- **From the Project view:** right-click a file, a folder or several files, and choose **Run '…' with Coverage** under Run and Debug, for the file's program or the tests in them.

The run shows in the Run tool window as any run does. When it ends, its coverage is kept as a **suite** and shown: in the **Coverage** tool window, and in the gutter of each file it covers.

## In the editor

Each line the run measured gets a bar in the gutter, left of the change markers:

- **green:** the line ran;
- **yellow:** the line ran, but a branch on it was never taken;
- **red:** the line never ran.

Rest the mouse on a bar to see how many times its line ran. Lines with no bar have no code of their own (blank lines, declarations).

## The Coverage tool window

**Coverage** lists the project's folders and files that the coverage covers, each with the share of its lines that ran and of its functions that were called, added up for each folder and for the project. Double-click a file (or press Enter) to open it at its first line that didn't run. The toolbar on its left has **Show Coverage Data…**, **Hide Coverage**, **Expand All** and **Collapse All**.

While no coverage is shown, the window says how to get some: links to **Run with Coverage** and **Show Coverage Data…**, and to this page.

## Suites

Every run with coverage is kept as a suite with the project (until you delete it), newest first. {{action:coverage.showData}} (**Show Coverage Data…**, in the Run menu and the Coverage window's toolbar) lists them:

- **Choose a suite** to show it on its own; **⇧⏎** adds it to those shown, merging their coverage (a line that ran in any of them ran).
- **Import an LCOV Report…** adds a report made elsewhere (by a CI job, or another tool that writes LCOV) as a suite.
- **Hide Coverage** ({{action:coverage.hide}}) takes the bars and the window's tree away; the suites stay.
- **Delete the Suites Shown** removes them and their reports.

In a project you haven't trusted yet, Run with Coverage waits for your trust, as runs do ([Project security](doc:project-security)).
