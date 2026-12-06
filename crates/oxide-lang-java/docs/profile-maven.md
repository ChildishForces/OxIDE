---
id: profile-maven
title: Java and Maven
group: Languages
order: 97
summary: How OxIDE works with Java and Kotlin projects built with Maven: the Maven tool window and its reload, running phases, goals and tests, and the JDK.
icon: Main.java
---
The Maven profile turns on when a project has a Maven build. It adds the **Maven** tool window and keeps it up to date as the POMs change. Java and Kotlin themselves (highlighting, the gutter's ▶, the language servers) are always on; see [Java, Kotlin and Gradle](doc:profile-gradle#the-language-servers) for the servers and [Languages and profiles](doc:languages-and-profiles) for how languages and profiles fit together.

## When the Maven profile is active

The profile turns on when the project's folder contains a `pom.xml`. When you open a file on its own, OxIDE opens the build it belongs to: the outermost of the folders above it that have a `pom.xml` (a multi-module build's parent).

## The Maven tool window

Open it with {{action:toolwindow.maven}}, or click **Maven** on the right-hand tool window stripe. It shows each module of the build (the root first) with its packaging (`jar`, `pom`, `war`…) and the Java release it compiles for (`java 17`, from `maven.compiler.release` or `.source`) on the right. Under each module:

| Row | What it shows |
|---|---|
| Lifecycle | Maven's phases: `clean`, `validate`, `compile`, `test`, `package`, `verify`, `install`, `site`, `deploy`. Double-click one, or press Enter on it, to run it on that module |
| Plugins | The module's plugins, as Maven has them once parents and defaults are applied, with their versions. Under each, its goals (`surefire:test`), run the same way. A plugin that's in your local repository lists all its goals; one that isn't yet lists the goals the build binds |
| Dependencies | Its own dependencies (`group:artifact:version`, a managed version filled in), with the scope on the right. A dependency on another module of the build opens that module's POM |

![The Maven tool window: a module with its packaging and Java release, its lifecycle phases, and its plugins with their versions and goals](screenshot:maven-window)

Press Enter or double-click a module to open its POM. A phase or goal on the build's root runs in the whole build; on a module, it runs with `-pl module -am` (that module and what it needs from the build). Its run configuration is named as in IntelliJ, `core [test]`. Type in the filter field at the top to keep only modules, phases, goals and dependencies whose names contain what you type. The toolbar has **Reload All Maven Projects** ({{action:maven.sync}}), **Expand All** and **Collapse All**.

## Reloading

A reload asks Maven for the build's effective POM (`help:effective-pom`): every module with its parents, profiles and properties applied. Nothing is compiled and dependencies aren't resolved. The first reload of a machine downloads Maven's help plugin; after that it takes about a second.

It runs when the project opens, when you choose {{action:maven.sync}}, and when a `pom.xml` or `.mvn`'s `maven.config`, `jvm.config`, `extensions.xml` or wrapper properties change. A save that leaves a file as it was doesn't count. Its step shows in the **Sync** tab of the Build window ({{action:toolwindow.build}}). To stop reloading on changes, turn off **Reload when POMs change** in **Settings ▸ Languages & Frameworks ▸ Java ▸ Maven**.

The Project view leaves out `target`.

## Which Maven

OxIDE runs the build's own wrapper (`mvnw`) when it has one, else `mvn` from your `PATH`. Without either, it uses the Maven that comes with IntelliJ Community's platform, if Java's language server has downloaded it.

## Running goals and tests

The **Maven** run configuration type runs any goals and arguments, in batch mode (`-B`), with `JAVA_HOME` set to the project's JDK (see [The JDK](doc:profile-gradle#the-jdk); with **Automatic** and `JAVA_HOME` already set, that one is kept). A ▶ in the gutter makes one:

| ▶ beside | Command |
|---|---|
| A test method (JUnit 4 or 5, TestNG, kotlin.test) | `test -Dtest=pkg.Class#method`, with `-pl module -am` in a module |
| A test class | `test -Dtest=pkg.Class` |

A run that runs tests (`test`, or a phase after it, without `-DskipTests`) reports each test to the test runner through Surefire's plain report: the tree shows each class, its methods and a parameterized test's cases (`[1]`, `[2]`), with their times and failures, as each class finishes. Rerunning chosen tests replaces any `-Dtest` with theirs. When a Maven build opens, OxIDE also suggests `mvn package` and `mvn test`. See [Run configurations](doc:run-configurations) and [Tests](doc:tests).

## Running a main class

A ▶ beside a `main` method makes an **Application** configuration (see [Running a main class](doc:profile-gradle#running-a-main-class)). In a Maven build, it compiles the module and what it needs and asks Maven for its runtime classpath (`compile dependency:build-classpath`), then runs the class with the project's JDK.

## Debugging

A Maven configuration that runs tests, or an Application, can be debugged, with IntelliJ Community's debugger as for Gradle builds (see [Java, Kotlin and Gradle](doc:profile-gradle#debugging)): Surefire's test JVM waits for the debugger on a free port (`-Dmaven.surefire.debug`), and OxIDE attaches once Surefire starts it. When the run starts several test JVMs one after another (each module's tests, with `-am` or from the build's root), the debugger attaches to each in turn, and the session ends when Maven does. Debug a test from the gutter's ▶, or the configuration with the Debug button.
