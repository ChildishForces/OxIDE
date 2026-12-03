---
id: tests
title: Tests
group: Run and debug
order: 61
summary: Running tests from the gutter or a configuration, reading results in the test runner, rerunning failed tests and going to a failure's source.
---
When a run configuration runs tests, OxIDE shows its results in a test runner inside the Run tool window, as IntelliJ does: a tree of tests that fills in as they run, the output of each test, and a summary. Which configurations count as test runs depends on the language: a language's configuration type reads its test tool's output, so the test runner works the same for every language that supports it.

## Running tests

- **From the gutter:** click the ▶ beside a test, or beside a group of tests (such as a module of tests), and choose **Run '…'** or **Debug '…'**. A group's ▶ runs every test in it.
- **From the caret:** {{action:run.runContext}} runs the test or group at or above the caret; {{action:debug.debugContext}} debugs it. The editor's context menu offers both.
- **From the Project view:** right-click a file with tests, or a folder of tests, and choose **Run '…'** or **Debug '…'**, or select it and press {{action:run.runContext}}. Select several files (⌘-click or ⇧-click) to run all their tests at once. Which folders count, and how several files run, depends on the language's tooling. See [Project view](doc:project-view).
- **A test configuration:** select a configuration that runs tests in the title bar and click **Run**, or press {{keys:run.run}}. Configurations the project suggests often include one per test suite. See [Run configurations](doc:run-configurations).

The results open in the **Run** tool window ({{action:toolwindow.run}}), in that configuration's tab.

## The test runner

A test run's tab shows the tests on the left and their output on the right.

**The results tree** has a node per level of the tests' names (for example, each module), with the tests under them. Each test shows its state: running (a spinner), passed, failed or ignored, with how long it took. A group shows the combined state of its tests. When a test fails, the way to it is opened so you can see it at once.

The toggles above the tree:

| Toggle | What it does |
|---|---|
| **Show Passed** | Shows or hides tests that passed. |
| **Show Ignored** | Shows or hides ignored tests. |
| **Expand All** / **Collapse All** | Opens or closes every group. |
| **Test Runner Settings** (the gear) | **Sort Alphabetically** and **Sort by Duration** (slowest first; choose it again for the order the tests ran in); **Track Running Test** (the test that's running is selected, its output shown; on at first); **Show Inline Statistics** (each test's time; on at first); **Scroll to Stack Trace** (a failed test's output opens at its failure); **Open Source at Exception** (Go to Source on a failed test goes to the line that failed); **Navigate with Single Click**; **Select First Failed Test When Finished**; and **Set Auto-Test Delay**: how long [Rerun Automatically](#rerun-automatically) waits after a change, 1 to 10 seconds. The options apply to every run and are kept (they're under Testing in **Settings ▸ Build, Execution, Deployment ▸ Build** too). |

**On the right**, above the output, the status sums up the run, for example "Tests failed: 1, passed: 2 of 4 tests – 5 ms" or "Tests passed: 3 of 3 tests – 5 ms", with a progress strip that turns red once a test fails. Below it is the output: the whole run's when the tree's top node is selected, otherwise just the selected test's (or group's). A failure's message is in red, and its `file:line` reference is a link you can click. A failed equality assertion is printed as IntelliJ prints one: what the test printed, the assertion's message, its **Expected** and **Actual** values (when each fits on a line), a **&lt;Click to see difference&gt;** link that opens [View Difference](#view-difference), then where it failed.

## Test history

OxIDE keeps each test run that finishes (not one you stop), with its results, each test's output and the console, as IntelliJ's Test History does: the last 10 runs of the project. Click **Test History** (the clock above the results tree, beside the gear) for the list, newest first: each run's configuration, when it ended and how it went. Choose one to open it in a tab of its own, named for the run and when it ended, as it was when it finished: its tree, the tests' outputs, failures with their places and View Difference, and its console. Such a tab has nothing to run again, so Rerun, Rerun Failed Tests, Rerun Automatically and Debug are off there.

## Rerun failed tests

After a run with failures, click **Rerun Failed Tests** in the Run tool window's toolbar. It runs only the tests that failed, in the same tab. The button is enabled when the run has failures and has finished.

To run the whole set again, use **Rerun** in the toolbar or in the title bar.

## Rerun automatically

Click **Rerun Automatically** (a ▶ with a circling arrow) in the Run tool window's toolbar while a test run is shown to have it run again whenever the project's files change, as IntelliJ's auto-test does. The button stays pressed while it's on. Each time a file changes on disk (your saves, autosaves included, or another app's changes; not build output or other excluded folders), OxIDE waits for the delay and then reruns that configuration in its tab. A run that's still going finishes first. The delay is 3 seconds at first; change it for the project with the test runner's **Test Runner Settings** (the gear above the results tree) ▸ **Set Auto-Test Delay**, 1 to 10 seconds, as in IntelliJ. It's also **AutoTest delay** in **Settings ▸ Build, Execution, Deployment ▸ Build**. Click the button again to turn it off. It lasts until OxIDE quits.

## Going to a test's source

- Double-click a test or group in the tree, or select it and press Enter, to open its source in the editor.
- Right-click a test or group for a menu with **Run '…'**, **Debug '…'** and **Go to Source**. Run and Debug make a configuration for just those tests.
- Click a `file:line` link in a failure's output to go to the line that failed.

## The failed line in the editor

When a test fails and its tool says where (the line of the failed assertion), the failing call on that line is underlined in the editor with an orange dotted line, as IntelliJ's failed line inspection marks runtime errors. When it failed somewhere else (in a helper, in a library), the mark goes on the test's own line that led there, as IntelliJ walks the stack to the test. Hover over it, or look at the end of the line, to read the failure's message. The mark is counted with the file's other problems and has a mark in the error stripe. It goes away when that test passes in a later run.

With the caret on the mark, a red bulb shows, and {{action:editor.showIntentionActions}} offers the inspection's quick fixes:

- **Debug '…'** adds a line breakpoint where the failure happened in your project (the innermost place in its stack that is in the project, which may be in a helper the test called) and debugs the test, so it stops just before failing;
- **Run '…'** runs the test again.

## View Difference

When a test fails an equality assertion, its expected and actual values can be compared side by side: right-click the test in the results tree and choose **View Difference**, select it and press {{keys:editor.duplicateLine}}, or click **&lt;Click to see difference&gt;** in its output. The values open in a diff tab, **Expected** on the left and **Actual** on the right, with the differences highlighted, as in IntelliJ's Comparison Failure window. Which assertions count depends on the language.

## Results in the gutter

After a run, each test's ▶ in the gutter shows its latest result: a green mark if it passed, a red one if it failed. A group's ▶ is red if any of its tests failed, and green if they all passed. The marks stay until that test runs again.

## A sound when tests finish

To hear when a test run ends, choose a sound for **Tests passed** and **Tests failed** in **Settings ▸ Appearance & Behavior ▸ Sounds**. You can also limit sounds to when OxIDE is in the background.

## Debugging a test

Use **Debug '…'** from a test's ▶ or from its menu in the results tree to run it under the debugger, with your breakpoints. See [Debugger](doc:debugger).
