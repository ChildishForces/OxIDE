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
    override fun didChangeWatchedFiles(params: DidChangeWatchedFilesParams) {}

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
        val infos: List<HighlightInfo> = readGivingWay { indicator ->
            run {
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
        }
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

    override fun hover(params: HoverParams): CompletableFuture<Hover?> = onProject { p ->
        val el = target(p, params.textDocument.uri, params.position) ?: return@onProject null
        val html = ReadAction.compute<String?, Throwable> {
            LanguageDocumentation.INSTANCE.forLanguage(el.language)?.generateDoc(el, null)
        } ?: return@onProject null
        Hover(MarkupContent(MarkupKind.MARKDOWN, markdown(html)))
    }
}
