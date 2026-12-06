---
id: profile-gradle
title: Java, Kotlin and Gradle
group: Languages
order: 96
summary: How OxIDE works with Java and Kotlin projects built with Gradle: the Gradle tool window and its sync, running tasks and tests, the JDK, and the language servers built on IntelliJ.
icon: Main.kt
---
OxIDE supports Java, Kotlin and Groovy as languages that are always on: highlighting, structure, the gutter's ▶ and language servers. The Gradle profile turns on when a project has a Gradle build. It adds the **Gradle** tool window and a sync that keeps it up to date. See [Languages and profiles](doc:languages-and-profiles) for how languages and profiles fit together.

## The languages

| | Java | Kotlin | Groovy |
|---|---|---|---|
| Files | `.java` | `.kt`, `.kts`, `build.gradle.kts`, `settings.gradle.kts` | `.groovy`, `.gradle`, `.gvy`, `.gy`, Jenkinsfiles |
| Language server | IntelliJ Community's Java analysis | JetBrains' kotlin-lsp | none |
| ▶ in the gutter | `main` methods, JUnit 4 and 5 and TestNG tests | `main` and `@Test` functions | |

- **Highlighting** in IntelliJ's colors: keywords, declarations, annotations, fields, constants and enum constants, type parameters. As in IntelliJ, class names and calls stay plain.
- **Doc comments rendered in place:** Javadoc and KDoc show as formatted text, and turn back into source when you put the caret in them.
- **Structure:** classes, interfaces, enums, records, objects and companions, with their methods, constructors, fields and properties (not local variables), with IntelliJ's icons, in the Structure tool window, **File Structure** ({{action:ide.fileStructure}}) and the breadcrumbs. They fold and stay pinned as sticky lines; imports fold too. In a Groovy build script, the top-level blocks (`plugins`, `dependencies`, a `tasks.register`) are listed.
- **New files:** the Project view's **New ▸ Java File** and **New ▸ Kotlin File**.
- **With the language servers:** errors and IntelliJ's inspections as you type, completion, Go to Declaration ({{action:editor.gotoDeclaration}}), Find Usages, documentation on hover and Quick Documentation, and parameter info; see [The language servers](#the-language-servers).

## When the Gradle profile is active

The profile turns on when the project's folder contains `settings.gradle(.kts)` or `build.gradle(.kts)`. When you open a file on its own, OxIDE opens the build it belongs to: the nearest folder above it with Gradle settings, else with a build script.

## The Gradle tool window

Open it with {{action:toolwindow.gradle}}, or click **Gradle** on the right-hand tool window stripe. It shows each project in the build (the root first, then `:app`, `:libs:core`…) with what it is (`application`, `library`, `kotlin`, `java`) and its Java toolchain (`java 17`) on the right. Under each project:

| Row | What it shows |
|---|---|
| Tasks | The project's tasks by group (`build`, `verification`…; ungrouped ones under `other`). Double-click a task, or press Enter on it, to run it |
| Dependencies | Its declared dependencies (`group:name:version`, versions from a version catalog filled in), with the configuration (`implementation`, `testImplementation`…) on the right. A dependency on another project opens that project's build script |
| Source Sets | Each source set (`main`, `test`…) and its source and resource folders; a folder that doesn't exist says `missing` |

Press Enter or double-click a project to open its build script. Type in the filter field at the top to keep only projects, tasks and dependencies whose names contain what you type. The toolbar has **Sync All Gradle Projects** ({{action:gradle.sync}}), **Expand All** and **Collapse All**.

## Syncing

The sync asks Gradle about your build, using the build's own wrapper (`gradlew`) when it has one. It runs OxIDE's init script with Gradle's `help` task: the projects are configured, and the script prints what the window shows. Nothing is compiled, and dependencies aren't resolved, so a sync is quick and needs no network once Gradle itself is set up.

It runs when the project opens, when you choose {{action:gradle.sync}}, and when a build script, `gradle.properties`, a version catalog (`*.versions.toml`) or the wrapper's properties change. A save that leaves a file as it was doesn't count. Its step shows in the **Sync** tab of the Build window ({{action:toolwindow.build}}). To stop syncing on changes, turn off **Sync when build scripts change** in **Settings ▸ Languages & Frameworks ▸ Java ▸ Gradle**.

The Project view leaves out `build`, `.gradle` and `.kotlin`.

## Running tasks and tests

The **Gradle** run configuration type runs any tasks and arguments with the build's wrapper. A ▶ in the gutter makes one:

| ▶ beside | Command |
|---|---|
| A test method (JUnit 4 or 5, TestNG, kotlin.test) | `:app:test --tests 'pkg.Class.method' --rerun` |
| A test class | `:app:test --tests 'pkg.Class' --rerun` |
| `main`, in a project with the `application` plugin | `:app:run` |

`--rerun` runs the tests even when Gradle thinks they're up to date. A run of a test task reports each test to the test runner as it finishes, through OxIDE's init script: the tree shows each class, its methods, and a parameterized test's cases under its method, with their times and failures. Rerunning chosen tests replaces any `--tests` with theirs. When a Gradle build opens, OxIDE also suggests `gradle build`, `gradle test` and, where a build applies the `application` plugin, `gradle run`. See [Run configurations](doc:run-configurations) and [Tests](doc:tests).

## Running a main class

A ▶ beside a `main` method or a Kotlin `fun main` that isn't in a project with the `application` plugin makes an **Application** configuration, as in IntelliJ. It has the main class (a Kotlin file's `main` is its file's class, `MainKt`), program arguments, VM options and a working directory. In a Gradle build it runs through Gradle: OxIDE's init script adds a task to the project that compiles it and runs the class on its runtime classpath, on the project's Java toolchain. A Java file outside any build runs from its source (`java Hello.java`). The ▶'s Debug debugs it the same way.

## Debugging

Java and Kotlin are debugged with IntelliJ Community's own debugger, which runs in Java's language server (see below), so breakpoints, stepping, variables and evaluation work as in IntelliJ. Click a line number to set a breakpoint, then debug a test from the gutter's ▶ (Debug), or debug a Gradle configuration with {{action:debug.debugContext}} or the Debug button. A configuration that runs a test task, `run` or an Application can be debugged: OxIDE starts its JVM waiting for the debugger on a free port, through an init script, and attaches once Gradle forks it. Test tasks run one JVM at a time while debugging, and projects one at a time (`--no-parallel`); the debugger attaches to each test JVM in turn, and the session ends when Gradle does. Log points, conditions and hit counts work as in IntelliJ (a log point's `{expression}`s are evaluated in Java), and so does [Set a value](doc:debugger#set-a-value). [Reload Changed Classes](doc:debugger#reload-changed-code) builds the classes again (`classes testClasses`, or Maven's `compile test-compile`) and IntelliJ's debugger loads what changed into the running program. View Breakpoints lists **Java: uncaught exceptions** and **Java: caught exceptions**: IntelliJ's "Any exception" breakpoint, off until you turn one on. The first time, the debugger waits for Java's language server to open the project. See [Debugging](doc:debugger).

## The JDK

OxIDE finds the JDKs on your machine: macOS's `JavaVirtualMachines` folders, Homebrew's `openjdk`s, SDKMAN's, Gradle's downloaded toolchains, mise's and asdf's, and `JAVA_HOME`. Choose one in **Settings ▸ Languages & Frameworks ▸ Java ▸ JDK** (per project). **Automatic** uses the version the project asks for in `.java-version`, `.sdkmanrc` or `.tool-versions`, else the newest found. A Gradle toolchain (`languageVersion = 17`) picks its own JDK among those found.

## The language servers

Java's language server is IntelliJ Community's own Java analysis, running in the background without its window: its errors and inspections, its completion, Go to Declaration and documentation. It runs on IntelliJ Community's platform, which OxIDE downloads the first time you open a Java file, after asking (about 660 MB), and on a JDK 25 or newer from those it found. Without one, OxIDE offers to download JetBrains Runtime 25 (about 100 MB, after asking) and runs it on that; an installed JDK 25 or newer is still used first. Kotlin's language server is JetBrains' kotlin-lsp, also downloaded after asking (about 365 MB). Files that other apps change, add or delete (a `git checkout`, a code generator) reach Java's server as they happen, and those changed while OxIDE was closed are found when it starts again, so errors and completion follow them. Each project gets its own server process; see [Languages and profiles](doc:languages-and-profiles#how-a-server-starts).

![Completion in Java from IntelliJ Community's analysis: a service's fields and methods, with their types and parameters](screenshot:java-completion)
