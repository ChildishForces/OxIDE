// OxIDE's Java language server (ADR 0019, D-463): IntelliJ Community's
// platform started headless (`ApplicationStarter` "oxide-lsp"), its Java
// analysis served over LSP on standard input and output with the lsp4j the
// platform bundles. OxIDE starts it (`oxide-lang-java`'s server.rs) with a
// config and system folder per project, the JDKs it found
// (`oxide.jdks`) and the project's (`oxide.jdk`). Proven by the spike
// (spikes/intellij-lsp-spike, D-461). The same process serves the debugger
// (OxideDap.kt, D-466).

package oxide.lsp

import com.intellij.codeInsight.TargetElementUtil
import com.intellij.codeInsight.completion.CodeCompletionHandlerBase
import com.intellij.codeInsight.completion.CompletionType
import com.intellij.codeInsight.daemon.impl.DaemonCodeAnalyzerImpl
import com.intellij.codeInsight.daemon.impl.HighlightInfo
import com.intellij.codeInsight.daemon.DaemonCodeAnalyzer
import com.intellij.codeInsight.lookup.LookupManager
import com.intellij.lang.LanguageDocumentation
import com.intellij.lang.annotation.HighlightSeverity
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.ModernApplicationStarter
import com.intellij.openapi.application.ReadAction
import com.intellij.openapi.application.WriteAction
import com.intellij.openapi.command.WriteCommandAction
import com.intellij.openapi.editor.Document
import com.intellij.openapi.editor.EditorFactory
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.progress.ProgressManager
import com.intellij.openapi.progress.util.ProgressIndicatorBase
import com.intellij.openapi.project.DumbService
import com.intellij.openapi.project.Project
import com.intellij.openapi.projectRoots.JavaSdk
import com.intellij.openapi.projectRoots.ProjectJdkTable
import com.intellij.openapi.roots.ModuleRootManager
import com.intellij.openapi.roots.ModuleRootModificationUtil
import com.intellij.openapi.roots.ProjectRootManager
import com.intellij.openapi.module.ModuleManager
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.psi.PsiDocumentManager
import com.intellij.psi.PsiFile
import com.intellij.psi.PsiManager
import com.intellij.ide.impl.ProjectUtil
import org.eclipse.lsp4j.*
import org.eclipse.lsp4j.jsonrpc.messages.Either
import org.eclipse.lsp4j.launch.LSPLauncher
import org.eclipse.lsp4j.services.*
import java.io.FileDescriptor
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.PrintStream
import java.net.URI
import java.nio.file.Path
import java.nio.file.Paths
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch

fun log(msg: String) = System.err.println("[oxide-lsp ${System.currentTimeMillis() % 100000}] $msg")

class OxideLspStarter : ModernApplicationStarter() {
    override suspend fun start(args: List<String>) {
        // LSP owns the real standard output; everything else goes to stderr.
        val lspOut = FileOutputStream(FileDescriptor.out)
        System.setOut(PrintStream(FileOutputStream(FileDescriptor.err), true))
        val server = Server()
        val launcher = LSPLauncher.createServerLauncher(server, FileInputStream(FileDescriptor.`in`), lspOut)
        server.client = launcher.remoteProxy
        log("listening")
        launcher.startListening().get()
        log("input closed")
        server.done.await()
    }
}

/** Counts the external system's project syncs (Gradle's, Maven's) under way. */
class SyncWatch : com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskNotificationListener {
    private val lock = Object()
    private var running = 0
    private var started = 0
    private val results = mutableListOf<String>()

    private fun isSync(id: com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskId) =
        id.type == com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskType.RESOLVE_PROJECT

    override fun onStart(projectPath: String, id: com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskId) {
        if (isSync(id)) started("${id.projectSystemId} $projectPath")
    }

    fun started(what: String) {
        synchronized(lock) { running++; started++ }
        log("sync started: $what")
    }

    fun ended(what: String) {
        synchronized(lock) { running--; results += "$what ended"; (lock as Object).notifyAll() }
        log("sync ended: $what")
    }
    override fun onSuccess(projectPath: String, id: com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskId) {
        if (isSync(id)) synchronized(lock) { results += "ok" }
    }
    override fun onFailure(projectPath: String, id: com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskId, e: Exception) {
        if (isSync(id)) synchronized(lock) { results += "failed: ${e.message}" }
        log("sync failed: ${e.message}")
    }
    override fun onEnd(projectPath: String, id: com.intellij.openapi.externalSystem.model.task.ExternalSystemTaskId) {
        if (!isSync(id)) return
        synchronized(lock) { running--; (lock as Object).notifyAll() }
    }

    /** Until a sync has run and none is running (or the time's up). */
    fun awaitAll(limit: java.time.Duration) {
        val end = System.currentTimeMillis() + limit.toMillis()
        synchronized(lock) {
            while ((started == 0 || running > 0) && System.currentTimeMillis() < end) {
                (lock as Object).wait(200)
            }
        }
    }

    fun summary(): String = synchronized(lock) { "$started sync(s): $results" }
}

/**
 * The project's files (or just `paths`) read again from disk, and those
 * that changed indexed again at once (D-478). Headless, IntelliJ runs no
 * file watcher; and a refresh alone left a file made while no server ran
 * out of the indexes (its classes not found). Each root's own refresh:
 * `VfsUtil.markDirtyAndRefresh` missed a file deleted meanwhile. Returns
 * how many files were indexed again.
 */
fun uriToPath(uri: String): Path = Paths.get(URI(uri))
fun pathToUri(p: String): String = Paths.get(p).toUri().toString().replace("file:///", "file:///")

/**
 * IntelliJ's documentation HTML as Markdown: its definition (`<pre>` or the
 * `definition` block) as a Java code block, then paragraphs, `<code>` as
 * code, bold and italics kept, sections (`@param`…) as lines, the rest of
 * the markup dropped.
 */
fun markdown(html: String): String {
    var s = html
    val def = Regex("(?s)<div class=['\"]definition['\"]>(.*?)</div>").find(s)
        ?: Regex("(?s)<pre>(.*?)</pre>").find(s)
    var head = ""
    if (def != null) {
        head = "```java\n" + plain(def.groupValues[1]).trim() + "\n```\n\n"
        s = s.removeRange(def.range)
    }
    s = s.replace(Regex("(?i)<br\\s*/?>"), "\n")
        .replace(Regex("(?i)</?p>|</div>|</tr>|<hr\\s*/?>"), "\n\n")
        .replace(Regex("(?i)</?(b|strong)>"), "**")
        .replace(Regex("(?i)</?(i|em)>"), "_")
        .replace(Regex("(?i)</?code>"), "`")
        .replace(Regex("(?i)<td[^>]*>"), " ")
    return head + plain(s).lines().joinToString("\n") { it.trimEnd() }
        .replace(Regex("\n{3,}"), "\n\n").trim()
}

/** Tags dropped and entities decoded. */
fun plain(html: String): String = html.replace(Regex("<[^>]+>"), "")
    .replace("&nbsp;", " ").replace("&#32;", " ").replace("&lt;", "<").replace("&gt;", ">")
    .replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")

class Server : LanguageServer, TextDocumentService, WorkspaceService, LanguageClientAware {
    lateinit var client: LanguageClient
    val done = CountDownLatch(1)
    @Volatile var project: Project? = null
    private val ready = CompletableFuture<Project>()

    override fun connect(client: LanguageClient) { this.client = client }
    override fun getTextDocumentService() = this
    override fun getWorkspaceService() = this

    override fun initialize(params: InitializeParams): CompletableFuture<InitializeResult> {
        val root = uriToPath(params.rootUri ?: params.workspaceFolders!!.first().uri)
        val jdkHome = System.getProperty("oxide.jdk") ?: System.getenv("JAVA_HOME")
        // Never save documents on our own (IntelliJ autosaves when idle).
        com.intellij.ide.GeneralSettings.getInstance().apply {
            isAutoSaveIfInactive = false
            isSaveOnFrameDeactivation = false
        }
        // An earlier process's debug adapter is gone.
        java.nio.file.Files.deleteIfExists(dapPortFile())
        // Open the project on a worker; requests wait for it (and indexing).
        ApplicationManager.getApplication().executeOnPooledThread {
            try {
                val t0 = System.currentTimeMillis()
                // A build tool's project syncs (IntelliJ's own Gradle and
                // Maven import); requests wait until its syncs have ended.
                val build = listOf("settings.gradle.kts", "settings.gradle", "build.gradle.kts", "build.gradle", "pom.xml")
                    .any { java.nio.file.Files.exists(root.resolve(it)) }
                val syncs = SyncWatch()
                com.intellij.openapi.externalSystem.service.notification.ExternalSystemProgressNotificationManager
                    .getInstance().addNotificationListener(syncs)
                // Maven's sync has its own events.
                ApplicationManager.getApplication().messageBus.connect().subscribe(
                    org.jetbrains.idea.maven.project.MavenSyncListener.TOPIC,
                    object : org.jetbrains.idea.maven.project.MavenSyncListener {
                        override fun syncStarted(project: Project) = syncs.started("maven")
                        override fun syncFinished(project: Project) = syncs.ended("maven")
                    },
                )
                registerJdks()
                val (p, linkedNow) = openOutside(root)
                log("opened ${p.name} in ${System.currentTimeMillis() - t0} ms")
                if (build) {
                    // A fresh link always syncs; a reopened project may (a
                    // changed build) or may not: a short grace for it to.
                    syncs.awaitAll(if (linkedNow) java.time.Duration.ofMinutes(10) else java.time.Duration.ofSeconds(3))
                    log("synced in ${System.currentTimeMillis() - t0} ms: ${syncs.summary()}")
                }
                setUpJdk(p, root, jdkHome, sourceRootFallback = !build)
                DumbService.getInstance(p).waitForSmartMode()
                log("smart after ${System.currentTimeMillis() - t0} ms")
                project = p
                ready.complete(p)
                // What changed on disk while no server ran (D-478).
                queue.execute {
                    try { reconcile(p) } catch (e: Throwable) { log("reconcile failed: $e") }
                }
                // The debugger (D-466), now that the project's there.
                try { startDebugAdapter(p) } catch (e: Throwable) { log("no debug adapter: $e") }
            } catch (e: Throwable) {
                log("open failed: $e")
                e.printStackTrace()
                ready.completeExceptionally(e)
            }
        }
        val caps = ServerCapabilities().apply {
            setTextDocumentSync(TextDocumentSyncKind.Full)
            completionProvider = CompletionOptions(false, listOf("."))
            setDefinitionProvider(true)
            // OxIDE's gutter markers (D-500): what implements or overrides
            // what, and what a method overrides.
            setImplementationProvider(true)
            setDeclarationProvider(true)
            // IntelliJ's intentions and quick fixes at ⌥Enter (D-514), their
            // edits worked out on a copy when chosen.
            codeActionProvider = Either.forRight(
                CodeActionOptions(listOf(CodeActionKind.QuickFix, CodeActionKind.RefactorRewrite))
                    .apply { resolveProvider = true },
            )
            setHoverProvider(true)
            diagnosticProvider = DiagnosticRegistrationOptions(false, false)
        }
        return CompletableFuture.completedFuture(InitializeResult(caps, ServerInfo("oxide-intellij", "spike")))
    }

    /**
     * The IntelliJ project for `root`, kept out of it: its files (`.idea`)
     * live in the system folder, and the user's build is linked into it
     * (Gradle's or Maven's import), else the folder is its module's content.
     */
    private fun openOutside(root: Path): Pair<Project, Boolean> {
        val key = Integer.toHexString(root.toString().hashCode())
        val base = Paths.get(com.intellij.openapi.application.PathManager.getSystemPath(), "oxide-projects", "${root.fileName}-$key")
        val fresh = !java.nio.file.Files.exists(base.resolve(".idea"))
        java.nio.file.Files.createDirectories(base)
        val p = ProjectUtil.openOrImport(base, com.intellij.ide.impl.OpenProjectTask { isNewProject = fresh; runConfigurators = false })
            ?: error("couldn't open $base")
        if (!fresh) return p to false
        val dir = LocalFileSystem.getInstance().refreshAndFindFileByNioFile(root) ?: error("no $root")
        val maven = org.jetbrains.idea.maven.wizards.MavenOpenProjectProvider()
        val gradleBuild = listOf("settings.gradle.kts", "settings.gradle", "build.gradle.kts", "build.gradle")
            .any { java.nio.file.Files.exists(root.resolve(it)) }
        when {
            gradleBuild -> kotlinx.coroutines.runBlocking {
                org.jetbrains.plugins.gradle.service.project.open.linkAndSyncGradleProject(p, dir)
            }
            maven.canOpenProject(dir) -> kotlinx.coroutines.runBlocking { maven.linkToExistingProjectAsync(dir, p) }
            else -> ApplicationManager.getApplication().invokeAndWait {
                WriteAction.run<Throwable> {
                    val m = ModuleManager.getInstance(p).newModule(base.resolve("${root.fileName}.iml"), "JAVA_MODULE")
                    ModuleRootModificationUtil.updateModel(m) { model ->
                        val entry = model.addContentEntry(dir)
                        entry.addSourceFolder(dir.findChild("src") ?: dir, false)
                        model.inheritSdk()
                    }
                }
            }
        }
        log("linked $root into ${p.basePath}")
        return p to true
    }

    /**
     * Every JDK OxIDE found (`oxide.jdks`, its homes), in IntelliJ's JDK
     * table, so a build's toolchain (Gradle's `languageVersion = 17`) finds
     * its JDK on import. Saved at once (the table is reloaded from disk).
     */
    private fun registerJdks() {
        val homes = (System.getProperty("oxide.jdks") ?: "").split(java.io.File.pathSeparator).filter { it.isNotBlank() }
        ApplicationManager.getApplication().invokeAndWait {
            WriteAction.run<Throwable> {
                val table = ProjectJdkTable.getInstance()
                for (home in homes) {
                    if (table.allJdks.any { it.homePath == home }) continue
                    val type = JavaSdk.getInstance()
                    val name = type.suggestSdkName(null, home)
                    val unique = generateSequence(name) { "$it'" }.first { table.findJdk(it) == null }
                    table.addJdk(type.createJdk(unique, home, false))
                    log("jdk $unique: $home")
                }
            }
            ApplicationManager.getApplication().saveSettings()
        }
    }

    /** A JDK for the project, and for a plain folder a module whose `src` is a source root. */
    private fun setUpJdk(p: Project, root: Path, jdkHome: String?, sourceRootFallback: Boolean) {
        ApplicationManager.getApplication().invokeAndWait {
            WriteAction.run<Throwable> {
                val table = ProjectJdkTable.getInstance()
                // The project's JDK (OxIDE's choice), among those registered.
                val sdk = ProjectRootManager.getInstance(p).projectSdk ?: run {
                    val home = jdkHome ?: return@run null
                    val jdk = table.allJdks.firstOrNull { it.homePath == home }
                        ?: JavaSdk.getInstance().createJdk("oxide-jdk", home, false).also { table.addJdk(it) }
                    ProjectRootManager.getInstance(p).projectSdk = jdk
                    jdk
                }
                log("project sdk: ${sdk?.name} ${sdk?.homePath}")
            }
            // Saved at once: IntelliJ reloads its global SDK table from disk
            // during startup, which drops a JDK only added in memory.
            ApplicationManager.getApplication().saveSettings()
            for (m in ModuleManager.getInstance(p).modules) {
                val roots = ModuleRootManager.getInstance(m).sourceRoots
                log("module ${m.name}: ${roots.size} source roots")
                if (roots.isEmpty() && sourceRootFallback) {
                    val dir = LocalFileSystem.getInstance().refreshAndFindFileByNioFile(root) ?: continue
                    val src = dir.findChild("src") ?: dir
                    ModuleRootModificationUtil.updateModel(m) { model ->
                        val entry = model.contentEntries.firstOrNull() ?: model.addContentEntry(dir)
                        entry.addSourceFolder(src, false)
                        model.inheritSdk()
                    }
                    log("added source root ${src.path}")
                }
            }
        }
    }

    override fun initialized(params: InitializedParams) {}
    override fun shutdown(): CompletableFuture<Any> = CompletableFuture.completedFuture(null)
    override fun exit() {
        // The editor owns the files: what the client sent is never saved.
        ApplicationManager.getApplication().invokeAndWait {
            val fdm = FileDocumentManager.getInstance()
            for (doc in fdm.unsavedDocuments) fdm.reloadFromDisk(doc)
        }
        java.nio.file.Files.deleteIfExists(dapPortFile())
        // In step with the disk until now (OxIDE's watcher told us since).
        runCatching { java.nio.file.Files.writeString(lastExitFile(), System.currentTimeMillis().toString()) }
        done.countDown()
        ApplicationManager.getApplication().invokeLater { ApplicationManager.getApplication().exit(true, true, false) }
    }

    // ── Documents ──────────────────────────────────────────────────────
    private fun file(uri: String): VirtualFile? =
        LocalFileSystem.getInstance().refreshAndFindFileByNioFile(uriToPath(uri))

    private fun document(uri: String): Document? = file(uri)?.let { f ->
        ReadAction.compute<Document?, Throwable> { FileDocumentManager.getInstance().getDocument(f) }
    }

    private fun setText(uri: String, text: String) {
        val p = ready.get()
        val doc = document(uri) ?: return
        ApplicationManager.getApplication().invokeAndWait {
            WriteCommandAction.runWriteCommandAction(p) {
                doc.setText(text.replace("\r\n", "\n"))
                PsiDocumentManager.getInstance(p).commitDocument(doc)
            }
        }
    }

    override fun didOpen(params: DidOpenTextDocumentParams) {
        queue.execute { setText(params.textDocument.uri, params.textDocument.text) }
    }
    override fun didChange(params: DidChangeTextDocumentParams) {
        val text = params.contentChanges.lastOrNull()?.text ?: return
        queue.execute { setText(params.textDocument.uri, text) }
    }
    override fun didClose(params: DidCloseTextDocumentParams) {}
    override fun didSave(params: DidSaveTextDocumentParams) {}
    override fun didChangeConfiguration(params: DidChangeConfigurationParams) {}
    private fun lastExitFile(): Path = Paths.get(com.intellij.openapi.application.PathManager.getSystemPath(), "oxide-last-exit")

    /**
     * Files changed while no server ran (D-478), found and handled as
     * OxIDE's watcher's are: on disk and modified since the last exit
     * (IntelliJ's own startup refresh may know a new file without indexing
     * it), or known to IntelliJ and gone from disk. Build output and tools'
     * folders are skipped. Nothing on a first run (the import indexes it
     * all) or after one that didn't exit.
     */
    private fun reconcile(p: Project) {
        val since = runCatching { java.nio.file.Files.readString(lastExitFile()).trim().toLong() }.getOrNull() ?: return
        val t0 = System.currentTimeMillis()
        val skip = setOf(".git", ".gradle", ".idea", ".kotlin", "build", "target", "out", "node_modules")
        val roots = ReadAction.compute<List<VirtualFile>, Throwable> { ProjectRootManager.getInstance(p).contentRoots.toList() }
            .let { all -> all.filter { r -> all.none { o -> o != r && com.intellij.openapi.vfs.VfsUtilCore.isAncestor(o, r, true) } } }
        val changed = mutableListOf<Path>()
        for (root in roots) {
            val dir = root.toNioPath()
            java.nio.file.Files.walkFileTree(dir, object : java.nio.file.SimpleFileVisitor<Path>() {
                override fun preVisitDirectory(d: Path, a: java.nio.file.attribute.BasicFileAttributes) =
                    if (d != dir && d.fileName.toString() in skip) java.nio.file.FileVisitResult.SKIP_SUBTREE
                    else java.nio.file.FileVisitResult.CONTINUE
                override fun visitFile(f: Path, a: java.nio.file.attribute.BasicFileAttributes): java.nio.file.FileVisitResult {
                    if (a.lastModifiedTime().toMillis() > since) changed.add(f)
                    return java.nio.file.FileVisitResult.CONTINUE
                }
                override fun visitFileFailed(f: Path, e: java.io.IOException) = java.nio.file.FileVisitResult.CONTINUE
            })
            ReadAction.run<Throwable> {
                com.intellij.openapi.vfs.VfsUtilCore.visitChildrenRecursively(root, object : com.intellij.openapi.vfs.VirtualFileVisitor<Any>() {
                    override fun visitFile(f: VirtualFile): Boolean {
                        if (f.isDirectory) return f == root || f.name !in skip
                        if (!java.nio.file.Files.exists(f.toNioPath())) changed.add(f.toNioPath())
                        return true
                    }
                })
            }
        }
        if (changed.isNotEmpty()) refreshFiles(changed.distinct())
        log("reconciled with disk in ${System.currentTimeMillis() - t0} ms: ${changed.size} changed")
    }

    /**
     * Files changed on disk (D-478: OxIDE's watcher; headless, IntelliJ
     * runs none). Refreshed, and those that exist indexed again (a refresh
     * alone left a new Kotlin file out of the indexes). A document holding
     * text the client sent and didn't save keeps it, unless the disk now
     * has the same text (the client saved it): then it's saved as is.
     */
    override fun didChangeWatchedFiles(params: DidChangeWatchedFilesParams) {
        val paths = params.changes.mapNotNull { runCatching { uriToPath(it.uri) }.getOrNull() }
        queue.execute {
            try {
                refreshFiles(paths)
            } catch (e: Throwable) {
                log("files changed: failed: $e")
                e.printStackTrace()
            }
        }
    }

    private fun refreshFiles(paths: List<Path>) {
        if (paths.isEmpty()) return
        ready.get()
        val fdm = FileDocumentManager.getInstance()
        val lfs = LocalFileSystem.getInstance()
        val refresh = mutableListOf<Path>()
        for (path in paths) {
            val known = lfs.findFileByNioFile(path)
            val doc = known?.let { ReadAction.compute<Document?, Throwable> { fdm.getCachedDocument(it) } }
            if (doc != null && fdm.isDocumentUnsaved(doc)) {
                val disk = runCatching { java.nio.file.Files.readString(path) }.getOrNull()?.replace("\r\n", "\n")
                if (disk != doc.text) continue
                ApplicationManager.getApplication().invokeAndWait { fdm.saveDocument(doc) }
            }
            // A deleted file: its folder, which no longer lists it.
            val target: Path = if (java.nio.file.Files.exists(path)) path else (path.parent ?: continue)
            refresh.add(target)
        }
        lfs.refreshNioFiles(refresh, false, true, null)
        // Indexed again now (a refresh alone left a new file out of the
        // indexes), so what the open files see is current; then the client
        // pulls their diagnostics again.
        val p = ready.get()
        val index = com.intellij.util.indexing.FileBasedIndex.getInstance()
        val files = refresh.mapNotNull { lfs.findFileByNioFile(it) }.filter { !it.isDirectory }
        for (vf in files) index.requestReindex(vf)
        // Once indexing's done (it may still run after an import: the
        // update throws meanwhile).
        if (files.isNotEmpty()) {
            DumbService.getInstance(p).runReadActionInSmartMode {
                index.ensureUpToDate(
                    com.intellij.psi.stubs.StubUpdatingIndex.INDEX_ID, p,
                    com.intellij.psi.search.GlobalSearchScope.filesScope(p, files))
            }
        }
        DumbService.getInstance(p).waitForSmartMode()
        client.refreshDiagnostics()
        log("files changed: ${paths.size}, refreshed ${refresh.size}, indexed again ${files.size}")
    }

    /** Requests and edits run one at a time, in the order they came (LSP's). */
    private val queue = java.util.concurrent.Executors.newSingleThreadExecutor { r -> Thread(r, "oxide-lsp-requests") }

    private fun <T> onProject(f: (Project) -> T): CompletableFuture<T> =
        CompletableFuture.supplyAsync({ f(ready.get()) }, queue)

    private fun psi(p: Project, uri: String): Pair<PsiFile, Document>? {
        val vf = file(uri) ?: return null
        return ReadAction.compute<Pair<PsiFile, Document>?, Throwable> {
            val f = PsiManager.getInstance(p).findFile(vf) ?: return@compute null
            val d = FileDocumentManager.getInstance().getDocument(vf) ?: return@compute null
            f to d
        }
    }

    private fun pos(d: Document, offset: Int): Position {
        val line = d.getLineNumber(offset)
        return Position(line, offset - d.getLineStartOffset(line))
    }
    private fun offset(d: Document, p: Position): Int =
        (d.getLineStartOffset(p.line.coerceAtMost(d.lineCount - 1)) + p.character).coerceAtMost(d.textLength)

    /**
     * `f` in a read action that a write action cancels (IntelliJ's own
     * background analysis does this), run again until it completes, in
     * smart mode.
     */
    private fun <T> readGivingWay(f: (com.intellij.codeInsight.daemon.impl.DaemonProgressIndicator) -> T): T {
        while (true) {
            val p = ready.get()
            DumbService.getInstance(p).waitForSmartMode()
            val indicator = com.intellij.codeInsight.daemon.impl.DaemonProgressIndicator()
            var result: Result<T>? = null
            val ran = ProgressManager.getInstance().runProcess<Boolean>({
                com.intellij.openapi.progress.util.ProgressIndicatorUtils.runInReadActionWithWriteActionPriority({
                    if (!DumbService.getInstance(p).isDumb) result = runCatching { f(indicator) }
                }, indicator)
            }, indicator)
            val r = result
            if (ran && r != null) {
                val e = r.exceptionOrNull()
                if (e !is com.intellij.openapi.progress.ProcessCanceledException) return r.getOrThrow()
            }
            Thread.sleep(20)
        }
    }

    // ── Diagnostics (pulled) ───────────────────────────────────────────
    override fun diagnostic(params: DocumentDiagnosticParams): CompletableFuture<DocumentDiagnosticReport> = onProject { p ->
        val t0 = System.currentTimeMillis()
        val (file, doc) = psi(p, params.textDocument.uri) ?: return@onProject DocumentDiagnosticReport(RelatedFullDocumentDiagnosticReport(emptyList()))
        val infos = highlightInfos(p, file, doc)
        for (h in infos) log("  info ${h.severity} ${h.startOffset}-${h.endOffset} ${h.description} [${h.inspectionToolId}]")
        val items = ReadAction.compute<List<Diagnostic>, Throwable> {
            infos.filter { it.severity.myVal >= HighlightSeverity.WEAK_WARNING.myVal && it.description != null }.map { h ->
                Diagnostic(
                    Range(pos(doc, h.startOffset), pos(doc, h.endOffset)),
                    h.description,
                    when {
                        h.severity.myVal >= HighlightSeverity.ERROR.myVal -> DiagnosticSeverity.Error
                        h.severity.myVal >= HighlightSeverity.WARNING.myVal -> DiagnosticSeverity.Warning
                        else -> DiagnosticSeverity.Information
                    },
                    "IntelliJ",
                    h.inspectionToolId,
                )
            }
        }
        log("diagnostics: ${items.size} in ${System.currentTimeMillis() - t0} ms")
        DocumentDiagnosticReport(RelatedFullDocumentDiagnosticReport(items))
    }

    /** The file's highlighting: its problems and their quick fixes. */
    private fun highlightInfos(p: Project, file: PsiFile, doc: Document): List<HighlightInfo> =
        readGivingWay { indicator ->
            var found: List<HighlightInfo> = emptyList()
            // The passes run inside a highlighting session, as the
            // daemon's and the test fixtures' do.
            com.intellij.codeInsight.daemon.impl.HighlightingSessionImpl.runInsideHighlightingSession(
                file,
                com.intellij.openapi.editor.colors.EditorColorsManager.getInstance().globalScheme,
                com.intellij.openapi.util.ProperTextRange(0, doc.textLength),
                false,
            ) { _ ->
                found = (DaemonCodeAnalyzer.getInstance(p) as DaemonCodeAnalyzerImpl).runMainPasses(file, doc, indicator)
            }
            found
        }

    // ── Code actions: IntelliJ's intentions and quick fixes (D-514) ─────

    /** An action at the caret: its title, LSP kind and IntelliJ action. */
    private class Found(val title: String, val kind: String, val action: com.intellij.codeInsight.intention.IntentionAction)

    /**
     * `f` with a headless editor on `doc`, its caret at `offset` (made and
     * released on the EDT, as editors must be).
     */
    private fun <T> withEditor(p: Project, doc: Document, offset: Int, f: (com.intellij.openapi.editor.Editor) -> T): T {
        var editor: com.intellij.openapi.editor.Editor? = null
        ApplicationManager.getApplication().invokeAndWait {
            editor = EditorFactory.getInstance().createEditor(doc, p).also { it.caretModel.moveToOffset(offset) }
        }
        try {
            return f(editor!!)
        } finally {
            ApplicationManager.getApplication().invokeAndWait { EditorFactory.getInstance().releaseEditor(editor!!) }
        }
    }

    /**
     * IntelliJ's actions at `offset`: the quick fixes of the problems
     * there, then the intentions available, as its ⌥Enter lists them.
     */
    private fun actionsAt(p: Project, file: PsiFile, doc: Document, offset: Int, editor: com.intellij.openapi.editor.Editor): List<Found> {
        val infos = highlightInfos(p, file, doc)
        // Fixes computed lazily (an unresolved name's imports): now, for
        // the problems at the caret.
        val updater = p.getService(com.intellij.codeInsight.quickfix.LazyQuickFixUpdater::class.java)
        for (h in infos) {
            if (offset < h.startOffset || offset > h.endOffset || !h.hasLazyQuickFixes()) continue
            runCatching { updater.waitQuickFixesSynchronously(h, p, doc) }
                .onFailure { log("lazy fixes: ${it.javaClass.simpleName}: ${it.message}") }
        }
        return readGivingWay { _ ->
            val out = mutableListOf<Found>()
            val seen = HashSet<String>()
            fun add(d: HighlightInfo.IntentionActionDescriptor, kind: String) {
                val a = d.action
                // Availability first: some fixes set their text there.
                if (!runCatching { a.isAvailable(p, editor, file) }.getOrDefault(false)) return
                val title = runCatching { a.text }.getOrNull() ?: return
                if (title.isBlank() || title.startsWith("(not initialized)") || !seen.add(title)) return
                out += Found(title, kind, a)
            }
            for (h in infos) {
                if (offset < h.startOffset || offset > h.endOffset) continue
                h.findRegisteredQuickFix<Any?> { d, _ -> add(d, CodeActionKind.QuickFix); null }
            }
            val info = com.intellij.codeInsight.daemon.impl.ShowIntentionsPass.getActionsToShow(editor, file)
            for (d in info.errorFixesToShow + info.inspectionFixesToShow) add(d, CodeActionKind.QuickFix)
            for (d in info.intentionsToShow) add(d, CodeActionKind.RefactorRewrite)
            out
        }
    }

    /**
     * "Import class" for the unresolved name at `offset` (D-517): IntelliJ
     * doesn't register its import fix headless, so it's made here, one
     * action a class of that name accessible from there, the import line
     * after the file's imports (or its package).
     */
    private fun importsAt(p: Project, file: PsiFile, doc: Document, uri: String, offset: Int): List<CodeAction> =
        readGivingWay { _ ->
            val java = file as? com.intellij.psi.PsiJavaFile ?: return@readGivingWay emptyList()
            val ref = com.intellij.psi.util.PsiTreeUtil.getParentOfType(
                file.findElementAt(offset) ?: file.findElementAt(maxOf(0, offset - 1)),
                com.intellij.psi.PsiJavaCodeReferenceElement::class.java,
            ) ?: return@readGivingWay emptyList()
            val name = ref.referenceName
            if (name == null || ref.isQualified || ref.resolve() != null) return@readGivingWay emptyList()
            val classes = com.intellij.psi.search.PsiShortNamesCache.getInstance(p)
                .getClassesByName(name, com.intellij.psi.search.GlobalSearchScope.allScope(p))
                .filter { c ->
                    c.qualifiedName != null &&
                        c.containingClass == null &&
                        com.intellij.psi.util.PsiUtil.isAccessible(p, c, ref, null)
                }
                .sortedBy { it.qualifiedName }
            val imports = java.importList?.allImportStatements.orEmpty()
            val (at, before, after) = when {
                imports.isNotEmpty() -> Triple(imports.last().textRange.endOffset, "\n", "")
                java.packageStatement != null -> Triple(java.packageStatement!!.textRange.endOffset, "\n\n", "")
                else -> Triple(0, "", "\n\n")
            }
            classes.map { c ->
                val q = c.qualifiedName!!
                CodeAction("Import class '$q'").apply {
                    kind = CodeActionKind.QuickFix
                    isPreferred = classes.size == 1
                    edit = WorkspaceEdit(
                        mapOf(uri to listOf(TextEdit(Range(pos(doc, at), pos(doc, at)), "${before}import $q;$after"))),
                    )
                }
            }
        }

    override fun codeAction(params: CodeActionParams): CompletableFuture<MutableList<Either<Command, CodeAction>>> = onProject { p ->
        val (file, doc) = psi(p, params.textDocument.uri) ?: return@onProject mutableListOf()
        val offset = ReadAction.compute<Int, Throwable> { offset(doc, params.range.start) }
        val found = withEditor(p, doc, offset) { editor -> actionsAt(p, file, doc, offset, editor) }
        val imports = importsAt(p, file, doc, params.textDocument.uri, offset)
            .map { Either.forRight<Command, CodeAction>(it) }
        found.map { f ->
            val data = com.google.gson.JsonObject().apply {
                addProperty("uri", params.textDocument.uri)
                addProperty("offset", offset)
                addProperty("title", f.title)
            }
            Either.forRight<Command, CodeAction>(CodeAction(f.title).apply {
                kind = f.kind
                this.data = data
            })
        }.toMutableList().let { (imports + it).toMutableList() }
    }

    /**
     * The chosen action's edit: IntelliJ's preview of it (run on a
     * non-physical copy, so nothing here changes), as one edit of the
     * span that differs. An action without a preview gets no edit.
     */
    override fun resolveCodeAction(unresolved: CodeAction): CompletableFuture<CodeAction> = onProject { p ->
        val data = (unresolved.data as? com.google.gson.JsonObject)
            ?: com.google.gson.JsonParser.parseString(unresolved.data.toString()).asJsonObject
        val uri = data.get("uri").asString
        val offset = data.get("offset").asInt
        val title = data.get("title").asString
        val (file, doc) = psi(p, uri) ?: return@onProject unresolved
        val newText: String? = withEditor(p, doc, offset) { editor ->
            val f = actionsAt(p, file, doc, offset, editor).firstOrNull { it.title == title }
            if (f == null) {
                log("resolve: '$title' no longer offered at $offset")
                return@withEditor null
            }
            readGivingWay { _ ->
                val info = com.intellij.codeInsight.intention.impl.preview.IntentionPreviewComputable(p, f.action, file, editor, offset).call()
                when (info) {
                    // The whole file as the action leaves it.
                    is com.intellij.codeInsight.intention.impl.preview.IntentionPreviewDiffResult -> info.newText
                    // An action's own preview: its snippet before and
                    // after, this file's (no other file named), put back
                    // where it is nearest the caret.
                    is com.intellij.codeInsight.intention.preview.IntentionPreviewInfo.CustomDiff -> {
                        val text = doc.text
                        val before = info.originalText()
                        if (info.fileName() != null || before.isEmpty()) {
                            null
                        } else {
                            var best = -1
                            var at = text.indexOf(before)
                            while (at >= 0) {
                                if (best < 0 || kotlin.math.abs(at - offset) < kotlin.math.abs(best - offset)) best = at
                                at = text.indexOf(before, at + 1)
                            }
                            if (best < 0) null
                            else text.substring(0, best) + info.modifiedText() + text.substring(best + before.length)
                        }
                    }
                    else -> {
                        log("resolve: '$title' has no preview (${info.javaClass.simpleName})")
                        null
                    }
                }
            }
        }
        if (newText != null) {
            val old = ReadAction.compute<String, Throwable> { doc.text }
            var a = 0
            while (a < old.length && a < newText.length && old[a] == newText[a]) a++
            var b = 0
            while (b < old.length - a && b < newText.length - a && old[old.length - 1 - b] == newText[newText.length - 1 - b]) b++
            val range = ReadAction.compute<Range, Throwable> { Range(pos(doc, a), pos(doc, old.length - b)) }
            unresolved.edit = WorkspaceEdit(mapOf(uri to listOf(TextEdit(range, newText.substring(a, newText.length - b)))))
        }
        unresolved
    }

    // ── Completion (a headless editor, as IntelliJ's tests do) ─────────
    override fun completion(params: CompletionParams): CompletableFuture<Either<MutableList<CompletionItem>, CompletionList>> = onProject { p ->
        val t0 = System.currentTimeMillis()
        val (_, doc) = psi(p, params.textDocument.uri) ?: return@onProject Either.forLeft(mutableListOf())
        // As diagnostics do: an import's re-indexing would leave it empty.
        DumbService.getInstance(p).waitForSmartMode()
        val out = mutableListOf<CompletionItem>()
        ApplicationManager.getApplication().invokeAndWait {
            val editor = EditorFactory.getInstance().createEditor(doc, p)
            try {
                editor.caretModel.moveToOffset(offset(doc, params.position))
                CodeCompletionHandlerBase(CompletionType.BASIC, true, false, true).invokeCompletion(p, editor)
                val lookup = LookupManager.getActiveLookup(editor)
                lookup?.items
                    // Postfix templates rewrite the expression before the
                    // dot: they need edits, not an insertion (later).
                    ?.filter { it !is com.intellij.codeInsight.template.postfix.completion.PostfixTemplateLookupElement }
                    ?.take(200)?.forEachIndexed { rank, el ->
                    out += CompletionItem(el.lookupString).apply {
                        // IntelliJ's ranking, kept.
                        sortText = "%04d".format(rank)
                        filterText = el.lookupString
                        val presentation = com.intellij.codeInsight.lookup.LookupElementPresentation()
                        el.renderElement(presentation)
                        detail = listOfNotNull(presentation.tailText, presentation.typeText).joinToString(" ").ifBlank { null }
                    }
                }
                (lookup as? com.intellij.codeInsight.lookup.impl.LookupImpl)?.hideLookup(true)
            } finally {
                EditorFactory.getInstance().releaseEditor(editor)
            }
        }
        log("completion: ${out.size} in ${System.currentTimeMillis() - t0} ms")
        Either.forLeft(out)
    }

    /**
     * A file the client can open: a local file as itself; a library's
     * source (inside a jar or the JDK's `src.zip`) copied, read-only, into
     * the system folder, mirroring its path in the archive.
     */
    private fun fileUri(vf: VirtualFile, d: Document): String {
        if (vf.isInLocalFileSystem) return vf.toNioPath().toUri().toString()
        val archive = vf.path.substringBefore("!/").substringAfterLast('/')
        val inner = vf.path.substringAfter("!/")
        val out = Paths.get(com.intellij.openapi.application.PathManager.getSystemPath(), "oxide-sources", archive, inner)
        java.nio.file.Files.createDirectories(out.parent)
        if (!java.nio.file.Files.exists(out)) {
            java.nio.file.Files.writeString(out, d.text)
            out.toFile().setReadOnly()
        }
        return out.toUri().toString()
    }

    // ── Definition and hover ───────────────────────────────────────────
    private fun target(p: Project, uri: String, at: Position): com.intellij.psi.PsiElement? {
        val (_, doc) = psi(p, uri) ?: return null
        var found: com.intellij.psi.PsiElement? = null
        ApplicationManager.getApplication().invokeAndWait {
            val editor = EditorFactory.getInstance().createEditor(doc, p)
            try {
                editor.caretModel.moveToOffset(offset(doc, at))
                found = TargetElementUtil.findTargetElement(editor,
                    TargetElementUtil.REFERENCED_ELEMENT_ACCEPTED or TargetElementUtil.ELEMENT_NAME_ACCEPTED)
            } finally {
                EditorFactory.getInstance().releaseEditor(editor)
            }
        }
        return found
    }

    override fun definition(params: DefinitionParams): CompletableFuture<Either<MutableList<out Location>, MutableList<out LocationLink>>> = onProject { p ->
        val el = target(p, params.textDocument.uri, params.position)
        val loc = el?.let {
            ReadAction.compute<Location?, Throwable> {
                val nav = it.navigationElement
                val vf = nav.containingFile?.virtualFile ?: return@compute null
                val d = FileDocumentManager.getInstance().getDocument(vf) ?: return@compute null
                val start = (nav as? com.intellij.psi.PsiNameIdentifierOwner)?.nameIdentifier?.textOffset ?: nav.textOffset
                Location(fileUri(vf, d), Range(pos(d, start), pos(d, start)))
            }
        }
        Either.forLeft(listOfNotNull(loc).toMutableList())
    }

    /** Where `el`'s name is (or the element, without a name). */
    private fun locationOf(el: com.intellij.psi.PsiElement): Location? {
        val nav = el.navigationElement
        val vf = nav.containingFile?.virtualFile ?: return null
        val d = FileDocumentManager.getInstance().getDocument(vf) ?: return null
        val start = (nav as? com.intellij.psi.PsiNameIdentifierOwner)?.nameIdentifier?.textOffset ?: nav.textOffset
        return Location(fileUri(vf, d), Range(pos(d, start), pos(d, start)))
    }

    /**
     * What implements or overrides the class or method at the position:
     * IntelliJ's Go to Implementation search (subclasses and implementing
     * classes, overriding methods), in the project and its libraries.
     */
    override fun implementation(params: ImplementationParams): CompletableFuture<Either<MutableList<out Location>, MutableList<out LocationLink>>> = onProject { p ->
        val el = target(p, params.textDocument.uri, params.position)
            ?: return@onProject Either.forLeft(mutableListOf<Location>())
        val found = readGivingWay {
            com.intellij.psi.search.searches.DefinitionsScopedSearch
                .search(el, com.intellij.psi.search.GlobalSearchScope.allScope(p))
                .findAll()
                .filter { it != el }
                .mapNotNull { locationOf(it) }
        }
        Either.forLeft(found.toMutableList())
    }

    /**
     * What the method at the position overrides or implements (its super
     * methods), else nothing: Go to Super Method.
     */
    override fun declaration(params: DeclarationParams): CompletableFuture<Either<MutableList<out Location>, MutableList<out LocationLink>>> = onProject { p ->
        val el = target(p, params.textDocument.uri, params.position)
        val found = (el as? com.intellij.psi.PsiMethod)?.let { m ->
            readGivingWay { m.findSuperMethods().mapNotNull { locationOf(it) } }
        } ?: emptyList()
        Either.forLeft(found.toMutableList())
    }

    override fun hover(params: HoverParams): CompletableFuture<Hover?> = onProject { p ->
        val el = target(p, params.textDocument.uri, params.position) ?: return@onProject null
        val html = ReadAction.compute<String?, Throwable> {
            LanguageDocumentation.INSTANCE.forLanguage(el.language)?.generateDoc(el, null)
        } ?: return@onProject null
        Hover(MarkupContent(MarkupKind.MARKDOWN, markdown(html)))
    }
}
