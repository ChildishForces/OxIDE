# ADR 0019: Java analysis from IntelliJ Community's platform, headless, behind LSP

- **Status:** accepted (maintainer, 2026-11-27). The spike (D-461, `spikes/intellij-lsp-spike`) proved it workable. Logged as D-461.
- **Builds on:** PLAN.md §2 and §7.5 (Java needs a JVM helper or a decade of work), D-065 (servers run out of process, over LSP), D-070/ADR 0006 (languages and profiles), D-456 (Roslyn's server, .NET out of process).

## Context

OxIDE is written in Rust, and its own code stays JVM-free. Java and Kotlin analysis worth having lives on the JVM. The options, as of November 2026:

- **Eclipse JDT LS:** mature, EPL-2.0, small (51 MB), what VS Code's Java runs. Its messages and checks are the Eclipse compiler's, not IntelliJ's.
- **JetBrains' "Java and Kotlin by IntelliJ IDEA"** (August 2026): IntelliJ's analysis over LSP, but proprietary. It's reportedly an Ultimate subscription after its preview, and it's aimed at VS Code-based editors.
- **IntelliJ Community's own analysis:** Apache-2.0, in `intellij-community`, with its Gradle and Maven importers. It has no LSP front end.

The maintainer asked what IntelliJ Community uses, since it's open source, and chose to **build a wrapper now** over JDT LS. Kotlin is served by JetBrains' kotlin-lsp, a separate choice.

## Decision

1. **OxIDE runs IntelliJ Community's platform as a Java language server.** An IntelliJ plugin of OxIDE's own (Kotlin, in `servers/intellij-lsp/`) adds an `ApplicationStarter` command that starts the platform headless and serves LSP over stdio, with the lsp4j it bundles. It answers:
   - **diagnostics** from IntelliJ's highlighting passes, its inspections included;
   - **completion** from its completion engine, in its ranking;
   - **navigation and hover**;
   - later, quick-fixes, refactorings and formatting as the protocol allows.
2. **The platform is IntelliJ Community's published build** (`ideaIC` in JetBrains' repository, 2026.3.x), fetched on first use with the user's consent, as servers are (the existing `Consent`). If that build ever stops being the Community code, OxIDE builds it from `intellij-community`'s source instead. It runs on a JDK 25+ that OxIDE finds.
3. **The user's folder stays clean.** IntelliJ's project files live in the server's own system folder. The user's Gradle or Maven build is linked into that project; a plain folder becomes a module's content root. Documents the client edits are never saved by the server.
4. **It runs quietly.** No statistics, no update checks, no data fetched beyond what the build itself downloads (Gradle's dependencies).

## Consequences

- **Java gets IntelliJ's analysis:** its messages, inspections, completion ranking and import of Gradle and Maven projects, in a Rust IDE.
- **OxIDE now ships JVM code of its own** (the plugin). The IDE stays Rust, and the server is a separate process, as Roslyn's (.NET) and rust-analyzer are.
- **It's heavy:**
  - a 662 MB download (2.2 GB unpacked) before Java works, plus an index;
  - about 1.3–1.45 GB of memory per project with a 1 GB heap (JDT LS: about 1 GB, 51 MB on disk);
  - first results in 2.5–6 s on the spike's samples.

  Trimming unused plugins from the unpacked platform is a likely saving.
- **The platform's API is internal and moves between versions.** The plugin is built against one version, and moving to the next is work each time, as it is for any IntelliJ plugin.
- **One server per project,** each with its own system folder, or the platform's single-instance lock handled.
- **Licensing** (not legal advice):
  - the build's `LICENSE.txt` is the "JetBrains Open-Source Build Terms", which say the build is Apache-2.0 code and add data collection and update terms, which the server switches off;
  - the Apache NOTICE is kept with anything distributed;
  - the plugin is OxIDE's (proprietary for now, D-002).
- **Fallback:** if this stops being workable, Eclipse JDT LS fits the same language contribution. The spike's driver measured it on the same projects.
