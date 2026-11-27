# intellij-lsp-spike: IntelliJ Community's Java analysis, headless, over LSP (D-461, ADR 0019)

Can OxIDE get IntelliJ-quality Java by running IntelliJ Community's open-source platform headless behind LSP? This spike answers that with an IntelliJ plugin (`server/`) whose `ApplicationStarter` command, `oxide-lsp`, serves LSP over stdio with the lsp4j the platform bundles. It also covers driving the plugin, measuring it against Eclipse JDT LS, and using it from OxIDE.

**Verdict: yes, go ahead.** All five checks work from OxIDE on plain, Gradle and Maven projects, with IntelliJ's own messages and inspections. The numbers are inside the plan's limits. The costs are size and memory (below).

## Setting up

Everything goes in `~/.cache/oxide-spike` (`SPIKE`), never in IntelliJ's own folders.

1. **Get the platform.** Download IntelliJ Community 2026.3.0.1's build from JetBrains' repository and unzip it to `$SPIKE/ideaIC`:
   `https://cache-redirector.jetbrains.com/intellij-repository/releases/com/jetbrains/intellij/idea/ideaIC/2026.3.0.1/ideaIC-2026.3.0.1.zip` (662 MB).
2. **Create `$SPIKE/home/idea.properties`.** It sets the config, system, plugins and log paths under `$SPIKE/home` and switches off update checks (see D-461).
3. **Build the plugin** (kotlinc 2.4 and a JDK 25+ on PATH): `server/build.sh $SPIKE/ideaIC $SPIKE/home/plugins`.
4. **Run it:** `run-server.sh` (stdio). `tools/launch.py` starts the platform from `product-info.json` (its class path, JVM arguments and VM options, plus headless). `idea.sh` is the Linux launcher and doesn't work here.
5. **Drive it:** `tools/drive.py ROOT FILE <server command…>`. It times initialize, the first and repeated diagnostics (pulled, or pushed for JDT LS), completion twice, go to definition, hover, and diagnostics after an edit, and samples the server's resident memory.
6. **From OxIDE:** `OXIDE_PLUGIN_PATH=spikes/intellij-lsp-spike/oxide-plugin` loads a spike-only plugin that sends `.java` files to `run-server.sh`. Its grammar is a symlink to Zig's, because plugins need one, so Java isn't highlighted by it.
7. **JDT LS** (the baseline): its latest build from `download.eclipse.org/jdtls/snapshots` (51 MB), started by `tools/jdtls.sh`.

The `src/` crate only exists because the workspace treats `spikes/*` as crates.

## What works (all five checks)

On three samples: a plain folder of sources, a Gradle 9.9 application (Guava, JUnit 5, Java 17 toolchain) and a Maven project (JUnit 5). Each check worked through the driver and from OxIDE (headless snapshots).

| Check | Result |
|---|---|
| **Import** | IntelliJ's own Gradle (Tooling API) and Maven importers. The JDK comes from the Gradle toolchain (IntelliJ found Zulu 17 for `languageVersion = 17` by itself). |
| **Edits** | `didOpen`/`didChange` set the document; nothing is ever saved to disk. |
| **Diagnostics** | The highlighting passes (`DaemonCodeAnalyzerImpl.runMainPasses` inside a highlighting session): errors **and inspections**, e.g. "Incompatible types. Found: 'java.lang.String', required: 'int'", "Modifier 'public' is redundant for method 'main()' since Java 25", unused variables. |
| **Completion** | A headless editor and `CodeCompletionHandlerBase`, as IntelliJ's tests do, in IntelliJ's ranking: `cart.` gives `add`, `size`, then `Object`'s methods. |
| **Definition, hover** | `TargetElementUtil` and the language's documentation provider. A library's source (the JDK's `src.zip`) is copied, read-only, into the system folder so a client can open it. |

## Numbers

M4 Max, Homebrew OpenJDK 27, warm Gradle daemon. Heap `-Xmx1g`, code cache 240 MB, serial GC.

| | IntelliJ wrapper | JDT LS |
|---|---|---|
| Download / unpacked | 662 MB / 2.2 GB, and a 342 MB index | 51 MB / 52 MB |
| First diagnostics, plain folder | 2.5 s (7.1 s with the JDK indexed from cold) | not run |
| First diagnostics, Maven | 3.4 s (its sync: 2.7 s) | 2.3 s |
| First diagnostics, Gradle | 6.1 s (its sync: 4.5 s) | 7.6 s |
| Diagnostics again / after an edit | 310 ms / 340 ms | not measured (pushed) |
| Completion, first / again | 360–600 ms / 23–70 ms | 50–80 ms / 10–14 ms |
| Definition, hover | 8–12 ms, 40–70 ms | 9–11 ms, not measured |
| Resident memory | 1.24–1.45 GB | about 1.0 GB |

With the platform's own `-Xmx2048m`, resident memory reached 2.8 GB. That's why the heap is set to 1 GB, which made no difference to the checks.

JDT LS's messages for the same mistakes are weaker ("Syntax error, insert "VariableDeclarators" to complete LocalVariableDeclaration"), and it reports no inspections.

## Found on the way (the product must handle these)

- **Licence:** the build's `LICENSE.txt` is the "JetBrains Open-Source Build Terms" (1.3). They state the build consists of Apache-2.0 code, add no restriction on use, and describe data collection and update checks. In this spike, statistics stayed off ("no enabled logger providers"), and update checks were pointed at nothing. One fetch remained: Gradle's JVM-compatibility table from `download.jetbrains.com`, once a day. The product turns it off.
- **Requests in LSP's order, and reads that give way to writes.** A plain long read action blocked a write the passes then needed: the first diagnostics took 63 s. With requests on one queue, and analysis in `runInReadActionWithWriteActionPriority` with retries in smart mode, they take 1.7 s.
- **Save the JDK at once.** A JDK added only in memory was dropped when IntelliJ reloaded its global SDK table from disk, and every name stopped resolving.
- **Never save documents.** IntelliJ saved the client's unsaved text to disk on exit. Autosave is now off, and unsaved documents are discarded on exit.
- **Keep IntelliJ's files out of the project.** IntelliJ makes `.idea/` in the project folder (JDT LS makes `.project`, `.classpath` and `.settings`). The wrapper now keeps its project in its system folder and links the user's Gradle or Maven build into it (`linkAndSyncGradleProject`, `MavenOpenProjectProvider.linkToExistingProjectAsync`). A plain folder becomes a module's content root. Nothing is written to the user's folder.
- **Wait for the import.** Gradle's sync reports through the external system's task events; Maven's through `MavenSyncListener`. On a reopen no sync may come, so the wait has a short grace period.
- **One instance per system folder.** A second process using the same folder hands its arguments to the first and exits. Each server needs its own system folder, or the lock handled.
- **Completion:** keep IntelliJ's order (`sortText`). Postfix templates (`.arg`, `.cast`…) are left out until they're sent as edits. A completion during the import's re-indexing came back empty once; completion should wait for smart mode as diagnostics do.
- The platform needs Java 25 or newer, and its jars target JVM 25. The artifact bundles no runtime.
