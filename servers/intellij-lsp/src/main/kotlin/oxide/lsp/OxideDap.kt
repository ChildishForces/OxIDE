// OxIDE's Java debugger (D-466): IntelliJ Community's own debugger, served
// over the Debug Adapter Protocol from the language server's process, which
// has the project open (its classes, sources and positions). It listens on
// a local port once the project's ready and writes where to
// `<system>/oxide-dap.port`; OxIDE connects there (`debugServer`).
//
// OxIDE starts the program waiting for a debugger (`-agentlib:jdwp`, Gradle's
// and Maven's tests the same way) and asks to attach; this attaches as
// IntelliJ's "Remote JVM Debug" configuration does, once OxIDE's
// breakpoints are in (`configurationDone`). Breakpoints are IntelliJ's line
// breakpoints (Java's, Kotlin's: the type that takes the line); threads,
// frames, variables and evaluation are its XDebugger tree, presented as
// text.

package oxide.lsp

import com.intellij.execution.RunManager
import com.intellij.execution.executors.DefaultDebugExecutor
import com.intellij.execution.remote.RemoteConfiguration
import com.intellij.execution.remote.RemoteConfigurationType
import com.intellij.execution.runners.ExecutionEnvironmentBuilder
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.application.PathManager
import com.intellij.openapi.application.ReadAction
import com.intellij.openapi.application.WriteAction
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.project.Project
import com.intellij.openapi.vfs.LocalFileSystem
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.ui.ColoredTextContainer
import com.intellij.ui.SimpleTextAttributes
import com.intellij.xdebugger.XDebugProcess
import com.intellij.xdebugger.XDebugSession
import com.intellij.xdebugger.XDebugSessionListener
import com.intellij.xdebugger.XDebuggerManager
import com.intellij.xdebugger.XDebuggerManagerListener
import com.intellij.xdebugger.XDebuggerUtil
import com.intellij.xdebugger.breakpoints.XBreakpointProperties
import com.intellij.xdebugger.breakpoints.XLineBreakpoint
import com.intellij.xdebugger.breakpoints.XLineBreakpointType
import com.intellij.xdebugger.evaluation.XDebuggerEvaluator
import com.intellij.xdebugger.frame.XCompositeNode
import com.intellij.xdebugger.frame.XDebuggerTreeNodeHyperlink
import com.intellij.xdebugger.frame.XExecutionStack
import com.intellij.xdebugger.frame.XFullValueEvaluator
import com.intellij.xdebugger.frame.XStackFrame
import com.intellij.xdebugger.frame.XSuspendContext
import com.intellij.xdebugger.frame.XValue
import com.intellij.xdebugger.frame.XValueChildrenList
import com.intellij.xdebugger.frame.XValueContainer
import com.intellij.xdebugger.frame.XValueGroup
import com.intellij.xdebugger.frame.XValueNode
import com.intellij.xdebugger.frame.XValuePlace
import com.intellij.xdebugger.frame.presentation.XValuePresentation
import com.intellij.xdebugger.impl.breakpoints.XExpressionImpl
import org.eclipse.lsp4j.debug.*
import org.eclipse.lsp4j.debug.launch.DSPLauncher
import org.eclipse.lsp4j.debug.services.IDebugProtocolClient
import org.eclipse.lsp4j.debug.services.IDebugProtocolServer
import org.eclipse.lsp4j.jsonrpc.ResponseErrorException
import org.eclipse.lsp4j.jsonrpc.messages.ResponseError
import org.eclipse.lsp4j.jsonrpc.messages.ResponseErrorCode
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths
import java.nio.file.StandardCopyOption
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import javax.swing.Icon

/** Where the debug adapter listens, for OxIDE: `127.0.0.1:<port>`. */
fun dapPortFile(): Path = Paths.get(PathManager.getSystemPath(), "oxide-dap.port")

/** Accepts debug sessions for `project`, one connection each. */
fun startDebugAdapter(project: Project) {
    val socket = ServerSocket(0, 50, InetAddress.getLoopbackAddress())
    java.lang.Thread({
        while (true) {
            val s = try { socket.accept() } catch (e: Exception) { return@Thread }
            java.lang.Thread({ DapSession(project).serve(s) }, "oxide-dap-session").apply { isDaemon = true }.start()
        }
    }, "oxide-dap-accept").apply { isDaemon = true }.start()
    val file = dapPortFile()
    val tmp = file.resolveSibling("oxide-dap.port.tmp")
    Files.writeString(tmp, "127.0.0.1:${socket.localPort}")
    Files.move(tmp, file, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
    log("debug adapter on ${socket.localPort}")
}

/**
 * DAP's log message (`count is {count}`, braces around expressions) as a
 * Java expression IntelliJ evaluates and logs: `"count is " + (count)`.
 */
fun logExpression(message: String): String {
    val parts = mutableListOf<String>()
    val text = StringBuilder()
    var i = 0
    fun flush() {
        if (text.isNotEmpty()) {
            parts += "\"" + text.toString().replace("\\", "\\\\").replace("\"", "\\\"") + "\""
            text.clear()
        }
    }
    while (i < message.length) {
        val c = message[i]
        val close = if (c == '{') message.indexOf('}', i + 1) else -1
        if (close > i + 1) {
            flush()
            parts += "(" + message.substring(i + 1, close) + ")"
            i = close + 1
        } else {
            text.append(c)
            i++
        }
    }
    flush()
    return if (parts.isEmpty()) "\"\"" else (listOf("\"\"") + parts).joinToString(" + ")
}

private fun <T> fail(msg: String): T =
    throw ResponseErrorException(ResponseError(ResponseErrorCode.InternalError, msg, null))

/** A value as text: its presentation, and whether it has children. */
private data class Shown(val value: String, val type: String?, val hasChildren: Boolean)

class DapSession(private val project: Project) : IDebugProtocolServer {
    private lateinit var client: IDebugProtocolClient
    private val pool = Executors.newCachedThreadPool { r -> java.lang.Thread(r, "oxide-dap").apply { isDaemon = true } }
    /**
     * Breakpoint changes, in order. `configurationDone` comes right after
     * the `setBreakpoints` requests, before they're answered: attaching
     * waits for this queue, so the breakpoints are in first.
     */
    private val breakpointQueue = Executors.newSingleThreadExecutor { r -> java.lang.Thread(r, "oxide-dap-breakpoints").apply { isDaemon = true } }
    @Volatile private var session: XDebugSession? = null
    @Volatile private var target: Pair<String, Int>? = null
    @Volatile private var configured = false
    private var connecting = false
    private val attached = CompletableFuture<Void?>()
    /** Why the next pause happens: a step or a pause asked for, else a breakpoint. */
    @Volatile private var reason = "breakpoint"

    // Handles, valid until the program resumes.
    private val refs = ConcurrentHashMap<Int, XValueContainer>()
    private val frames = ConcurrentHashMap<Int, XStackFrame>()
    private val stacks = ConcurrentHashMap<Int, XExecutionStack>()
    private val next = AtomicInteger(1)

    fun serve(socket: Socket) {
        val launcher = DSPLauncher.createServerLauncher(this, socket.getInputStream(), socket.getOutputStream())
        client = launcher.remoteProxy
        // OxIDE owns the breakpoints: none left from an earlier session.
        clearBreakpoints()
        log("debug session connected")
        try {
            launcher.startListening().get()
        } catch (e: Exception) {
            log("debug session: $e")
        }
        log("debug session closed")
        closed = true
        com.intellij.openapi.util.Disposer.dispose(disposable)
        session?.let { s -> ApplicationManager.getApplication().invokeLater { s.stop() } }
        clearBreakpoints()
        pool.shutdown()
        breakpointQueue.shutdown()
    }

    private fun <T> async(f: () -> T): CompletableFuture<T> = CompletableFuture.supplyAsync({
        try { f() } catch (e: ResponseErrorException) { throw e } catch (e: Throwable) {
            log("debug request failed: $e"); e.printStackTrace(); fail(e.message ?: e.toString())
        }
    }, pool)

    private fun onEdt(f: () -> Unit) = ApplicationManager.getApplication().invokeAndWait(f)

    // ── Starting ───────────────────────────────────────────────────────
    override fun initialize(args: InitializeRequestArguments): CompletableFuture<Capabilities> {
        // Breakpoints can come at once: they're IntelliJ's before the
        // program is attached to.
        pool.execute { java.lang.Thread.sleep(50); client.initialized() }
        return CompletableFuture.completedFuture(Capabilities().apply {
            supportsConfigurationDoneRequest = true
            supportsConditionalBreakpoints = true
            supportsEvaluateForHovers = true
            supportsTerminateRequest = true
            supportsSetVariable = true
            supportsLogPoints = true
            supportsHitConditionalBreakpoints = true
            exceptionBreakpointFilters = arrayOf(
                ExceptionBreakpointsFilter().apply { filter = "uncaught"; label = "Uncaught exceptions" },
                ExceptionBreakpointsFilter().apply { filter = "caught"; label = "Caught exceptions" },
            )
        })
    }

    override fun attach(args: MutableMap<String, Any>): CompletableFuture<Void> {
        val host = args["hostName"] as? String ?: "127.0.0.1"
        val port = (args["port"] as? Number)?.toInt() ?: (args["port"] as? String)?.toIntOrNull()
            ?: return CompletableFuture.failedFuture(ResponseErrorException(
                ResponseError(ResponseErrorCode.InvalidParams, "No port to attach to", null)))
        target = host to port
        connectWhenReady()
        @Suppress("UNCHECKED_CAST")
        return attached as CompletableFuture<Void>
    }

    override fun launch(args: MutableMap<String, Any>): CompletableFuture<Void> =
        CompletableFuture.failedFuture(ResponseErrorException(ResponseError(
            ResponseErrorCode.InvalidRequest, "Launch the program waiting for a debugger and attach", null)))

    override fun configurationDone(args: ConfigurationDoneArguments?): CompletableFuture<Void> {
        configured = true
        connectWhenReady()
        return CompletableFuture.completedFuture(null)
    }

    /** Attach once both the target is known and the breakpoints are in. */
    @Synchronized private fun connectWhenReady() {
        val (host, port) = target ?: return
        if (!configured || connecting) return
        connecting = true
        pool.execute {
            try {
                check(refreshed)
                breakpointQueue.submit {}.get()
                // What IntelliJ says about breakpoints: a log point's
                // message, one it couldn't place. For this session only.
                project.messageBus.connect(disposable).subscribe(
                    com.intellij.xdebugger.breakpoints.XBreakpointListener.TOPIC,
                    object : com.intellij.xdebugger.breakpoints.XBreakpointListener<com.intellij.xdebugger.breakpoints.XBreakpoint<*>> {
                        override fun breakpointLogMessage(b: com.intellij.xdebugger.breakpoints.XBreakpoint<*>, session: XDebugSession, message: String) {
                            client.output(OutputEventArguments().apply {
                                category = OutputEventArgumentsCategory.CONSOLE
                                output = if (message.endsWith("\n")) message else message + "\n"
                            })
                        }
                        override fun breakpointPresentationUpdated(b: com.intellij.xdebugger.breakpoints.XBreakpoint<*>, session: XDebugSession?) {
                            val msg = (b as? com.intellij.xdebugger.impl.breakpoints.XBreakpointBase<*, *, *>)?.errorMessage
                            if (!msg.isNullOrBlank() && b is XLineBreakpoint<*>) log("breakpoint ${b.shortFilePath}:${b.line + 1}: $msg")
                        }
                    })
                attachTo(host, port)
                attached.complete(null)
            } catch (e: Throwable) {
                log("attach failed: $e")
                attached.completeExceptionally(ResponseErrorException(ResponseError(
                    ResponseErrorCode.InternalError, "Couldn't attach to $host:$port: ${e.message}", null)))
                client.terminated(TerminatedEventArguments())
            }
        }
    }

    @Volatile private var closed = false
    /** What lives as long as this connection (its listeners). */
    private val disposable = com.intellij.openapi.util.Disposer.newDisposable("oxide-dap-session")

    /** Wait for the program on `port`, attach, and follow its session. */
    private fun attachTo(host: String, port: Int) {
        awaitListening(host, port)
        val s = connect(host, port)
        session = s
        s.addSessionListener(Listener(s))
        log("attached to $host:$port")
    }

    /**
     * Until the program listens (it may still be starting: a build tool
     * forks it after its build). A connection closed without JDWP's
     * handshake leaves the JVM listening.
     */
    private fun awaitListening(host: String, port: Int) {
        val end = System.currentTimeMillis() + 600_000
        while (!closed && System.currentTimeMillis() < end) {
            try {
                java.net.Socket().use { it.connect(java.net.InetSocketAddress(host, port), 500) }
                return
            } catch (e: java.io.IOException) {
                java.lang.Thread.sleep(200)
            }
        }
        error("nothing listens on $host:$port")
    }

    /** IntelliJ's "Remote JVM Debug", run in the debugger: its session. */
    private fun connect(host: String, port: Int): XDebugSession {
        val settings = RunManager.getInstance(project).createConfiguration(
            "OxIDE $host:$port", RemoteConfigurationType.getInstance().factory)
        (settings.configuration as RemoteConfiguration).apply {
            HOST = host
            PORT = port.toString()
            SERVER_MODE = false
            USE_SOCKET_TRANSPORT = true
        }
        val started = CompletableFuture<XDebugSession>()
        val bus = project.messageBus.connect()
        bus.subscribe(XDebuggerManager.TOPIC, object : XDebuggerManagerListener {
            override fun processStarted(debugProcess: XDebugProcess) {
                started.complete(debugProcess.session)
            }
        })
        ApplicationManager.getApplication().invokeLater {
            try {
                val env = ExecutionEnvironmentBuilder.create(DefaultDebugExecutor.getDebugExecutorInstance(), settings).build()
                env.runner.execute(env)
            } catch (e: Throwable) {
                started.completeExceptionally(e)
            }
        }
        try {
            return started.get(60, TimeUnit.SECONDS)
        } finally {
            bus.disconnect()
        }
    }

    private inner class Listener(private val s: XDebugSession) : XDebugSessionListener {
        override fun sessionPaused() {
            pool.execute {
                forget()
                val stack = s.suspendContext?.activeExecutionStack
                // An exception breakpoint's stop: the exception's class.
                val thrown = ((s.suspendContext as? com.intellij.debugger.engine.SuspendContextImpl)?.eventSet
                    ?.firstOrNull { it is com.sun.jdi.event.ExceptionEvent } as? com.sun.jdi.event.ExceptionEvent)
                    ?.let { runCatching { it.exception().referenceType().name() }.getOrNull() }
                client.stopped(StoppedEventArguments().apply {
                    reason = if (thrown != null) "exception" else this@DapSession.reason
                    if (thrown != null) { description = thrown; text = thrown }
                    threadId = stack?.let { threadId(it) }
                    allThreadsStopped = true
                })
                this@DapSession.reason = "breakpoint"
            }
        }

        override fun sessionResumed() {
            pool.execute {
                forget()
                client.continued(ContinuedEventArguments().apply { threadId = 0; allThreadsContinued = true })
            }
        }

        /**
         * The JVM went. A build tool may start another on the same port
         * (Maven's next module's tests, Gradle's next test task): it's
         * waited for and attached to, in the same session (D-479). The
         * session ends when OxIDE closes it (the build ended, or Stop).
         */
        override fun sessionStopped() {
            pool.execute {
                if (closed) return@execute
                val (host, port) = target ?: return@execute
                forget()
                client.output(OutputEventArguments().apply {
                    category = OutputEventArgumentsCategory.CONSOLE
                    output = "The program's JVM ended; the debugger waits for the next one on port $port\n"
                })
                try {
                    attachTo(host, port)
                } catch (e: Throwable) {
                    if (!closed) {
                        client.exited(ExitedEventArguments().apply { exitCode = 0 })
                        client.terminated(TerminatedEventArguments())
                    }
                }
            }
        }
    }

    private fun forget() {
        refs.clear(); frames.clear(); stacks.clear()
    }

    // ── Breakpoints ────────────────────────────────────────────────────
    private fun clearBreakpoints() {
        onEdt {
            WriteAction.run<Throwable> {
                val m = XDebuggerManager.getInstance(project).breakpointManager
                for (b in m.allBreakpoints) if (b is XLineBreakpoint<*>) m.removeBreakpoint(b)
            }
        }
    }

    /** The line breakpoint type that takes this line (Java's, Kotlin's), if any. */
    private fun typeAt(file: VirtualFile, line: Int): XLineBreakpointType<*>? = ReadAction.compute<XLineBreakpointType<*>?, Throwable> {
        XDebuggerUtil.getInstance().lineBreakpointTypes
            .filter { it.canPutAt(file, line, project) }
            .maxByOrNull { it.priority }
    }

    @Suppress("UNCHECKED_CAST")
    private fun <P : XBreakpointProperties<*>> addLine(type: XLineBreakpointType<P>, file: VirtualFile, line: Int): XLineBreakpoint<P> =
        XDebuggerManager.getInstance(project).breakpointManager
            .addLineBreakpoint(type, file.url, line, type.createBreakpointProperties(file, line))

    /**
     * The project's files as they are on disk, indexed: files the build or
     * another server made since are found (a breakpoint's file, the classes
     * a position maps to). Once a session.
     */
    private val refreshed by lazy {
        val roots = ReadAction.compute<Array<VirtualFile>, Throwable> {
            com.intellij.openapi.roots.ProjectRootManager.getInstance(project).contentRoots
        }
        com.intellij.openapi.vfs.VfsUtil.markDirtyAndRefresh(false, true, true, *roots)
        com.intellij.openapi.project.DumbService.getInstance(project).waitForSmartMode()
        true
    }

    override fun setBreakpoints(args: SetBreakpointsArguments): CompletableFuture<SetBreakpointsResponse> = CompletableFuture.supplyAsync({
        try { placeBreakpoints(args) } catch (e: ResponseErrorException) { throw e } catch (e: Throwable) {
            log("setBreakpoints failed: $e"); fail(e.message ?: e.toString())
        }
    }, breakpointQueue)

    private fun placeBreakpoints(args: SetBreakpointsArguments): SetBreakpointsResponse {
        val path = args.source.path ?: fail("No file")
        check(refreshed)
        val file = LocalFileSystem.getInstance().refreshAndFindFileByPath(path)
        // A file made while the server wasn't watching (no file watcher
        // runs headless) is in the VFS once refreshed, but not in the
        // indexes a position's classes come from (a Kotlin file's facade):
        // indexed again, now.
        if (file != null) {
            com.intellij.util.indexing.FileBasedIndex.getInstance().requestReindex(file)
            com.intellij.openapi.project.DumbService.getInstance(project).runReadActionInSmartMode {
                com.intellij.util.indexing.FileBasedIndex.getInstance().ensureUpToDate(
                    com.intellij.psi.stubs.StubUpdatingIndex.INDEX_ID, project,
                    com.intellij.psi.search.GlobalSearchScope.fileScope(project, file))
            }
        }
        com.intellij.openapi.project.DumbService.getInstance(project).waitForSmartMode()
        val wanted = args.breakpoints ?: emptyArray()
        val out = arrayOfNulls<Breakpoint>(wanted.size)
        onEdt {
            WriteAction.run<Throwable> {
                val m = XDebuggerManager.getInstance(project).breakpointManager
                for (b in m.allBreakpoints) {
                    if (b is XLineBreakpoint<*> && file != null && b.fileUrl == file.url) m.removeBreakpoint(b)
                }
                wanted.forEachIndexed { i, sb ->
                    val line = sb.line - 1
                    val type = file?.let { typeAt(it, line) }
                    val added = if (file != null && type != null) {
                        @Suppress("UNCHECKED_CAST")
                        addLine(type as XLineBreakpointType<XBreakpointProperties<*>>, file, line).also { bp ->
                            sb.condition?.takeIf { it.isNotBlank() }?.let { bp.conditionExpression = XExpressionImpl.fromText(it) }
                            // A log point: its message, as an expression; it doesn't stop.
                            sb.logMessage?.takeIf { it.isNotBlank() }?.let {
                                bp.logExpressionObject = XExpressionImpl.fromText(logExpression(it))
                                bp.suspendPolicy = com.intellij.xdebugger.breakpoints.SuspendPolicy.NONE
                            }
                            // A hit count: IntelliJ's pass count.
                            sb.hitCondition?.trim()?.toIntOrNull()?.takeIf { it > 0 }?.let { n ->
                                (bp.properties as? org.jetbrains.java.debugger.breakpoints.properties.JavaBreakpointProperties<*>)?.apply {
                                    setCOUNT_FILTER_ENABLED(true)
                                    setCOUNT_FILTER(n)
                                }
                            }
                        }
                    } else null
                    out[i] = Breakpoint().apply {
                        isVerified = added != null
                        this.line = sb.line
                        if (added == null) message = "Not a line code runs on"
                    }
                }
            }
        }
        log("breakpoints in ${file?.name}: ${out.joinToString { "${it?.line}${if (it?.isVerified == true) "" else " (not placed)"}" }}")
        return SetBreakpointsResponse().apply { breakpoints = out.requireNoNulls() }
    }

    /**
     * IntelliJ's "Any exception" breakpoint (Java's default exception
     * breakpoint), on for the filters asked for: uncaught, caught.
     */
    override fun setExceptionBreakpoints(args: SetExceptionBreakpointsArguments?): CompletableFuture<SetExceptionBreakpointsResponse> =
        CompletableFuture.supplyAsync({
            val filters = args?.filters?.toSet() ?: emptySet()
            onEdt {
                WriteAction.run<Throwable> {
                    val type = XDebuggerUtil.getInstance()
                        .findBreakpointType(com.intellij.debugger.ui.breakpoints.JavaExceptionBreakpointType::class.java)
                    val m = XDebuggerManager.getInstance(project).breakpointManager
                    for (b in m.getDefaultBreakpoints(type)) {
                        val p = b.properties ?: continue
                        p.NOTIFY_UNCAUGHT = "uncaught" in filters
                        p.NOTIFY_CAUGHT = "caught" in filters
                        b.isEnabled = filters.isNotEmpty()
                        (b as? com.intellij.xdebugger.impl.breakpoints.XBreakpointBase<*, *, *>)?.fireBreakpointChanged()
                    }
                }
            }
            log("exception breakpoints: $filters")
            SetExceptionBreakpointsResponse()
        }, breakpointQueue)

    // ── Setting values ─────────────────────────────────────────────────
    override fun setVariable(args: SetVariableArguments): CompletableFuture<SetVariableResponse> = async {
        val parent = refs[args.variablesReference] ?: fail("No such variables")
        val child = children(parent).firstOrNull { it.first == args.name }?.second as? XValue
            ?: fail("No variable ${args.name}")
        // Its presentation first: a value knows whether it can be set once
        // it's been computed.
        present(child)
        val modifier = runCatching { child.modifierAsync.get(5, TimeUnit.SECONDS) }.getOrNull()
            ?: child.modifier ?: fail("${args.name} can't be set")
        val done = CompletableFuture<Unit>()
        modifier.setValue(XExpressionImpl.fromText(args.value), object : com.intellij.xdebugger.frame.XValueModifier.XModificationCallback {
            override fun valueModified() { done.complete(Unit) }
            override fun errorOccurred(errorMessage: String) { done.completeExceptionally(Exception(errorMessage)) }
        })
        try {
            done.get(30, TimeUnit.SECONDS)
        } catch (e: java.util.concurrent.ExecutionException) {
            fail(e.cause?.message ?: "Couldn't set it")
        }
        // Its value now, read again.
        val now = children(parent).firstOrNull { it.first == args.name }?.second as? XValue ?: child
        val (v, t) = javaStyle(present(now))
        SetVariableResponse().apply {
            value = v
            type = t
            variablesReference = if (present(now).hasChildren) next.getAndIncrement().also { refs[it] = now } else 0
        }
    }

    // ── Threads and frames ─────────────────────────────────────────────
    private fun threadId(stack: XExecutionStack): Int {
        val id = (stack as? com.intellij.debugger.engine.JavaExecutionStack)
            ?.threadProxy?.threadReference?.uniqueID()?.toInt()
            ?: (stack.displayName.hashCode() and 0x7fffffff)
        stacks[id] = stack
        return id
    }

    private fun executionStacks(ctx: XSuspendContext): List<XExecutionStack> {
        val f = CompletableFuture<List<XExecutionStack>>()
        val acc = mutableListOf<XExecutionStack>()
        ctx.computeExecutionStacks(object : XSuspendContext.XExecutionStackContainer {
            override fun addExecutionStack(executionStacks: List<XExecutionStack>, last: Boolean) {
                synchronized(acc) { acc += executionStacks; if (last) f.complete(acc.toList()) }
            }
            override fun errorOccurred(errorMessage: String) { synchronized(acc) { f.complete(acc.toList()) } }
        })
        return try { f.get(10, TimeUnit.SECONDS) } catch (e: Exception) { synchronized(acc) { acc.toList() } }
    }

    override fun threads(): CompletableFuture<ThreadsResponse> = async {
        val ctx = session?.takeIf { it.isSuspended }?.suspendContext
        val list = ctx?.let { executionStacks(it) } ?: emptyList()
        ThreadsResponse().apply {
            threads = list.map { st ->
                org.eclipse.lsp4j.debug.Thread().apply {
                    id = threadId(st)
                    name = (st as? com.intellij.debugger.engine.JavaExecutionStack)?.threadProxy?.let {
                        try { it.name() } catch (e: Exception) { null }
                    } ?: st.displayName
                }
            }.toTypedArray()
        }
    }

    private fun stackFrames(stack: XExecutionStack, max: Int): List<XStackFrame> {
        val f = CompletableFuture<List<XStackFrame>>()
        val acc = mutableListOf<XStackFrame>()
        stack.computeStackFrames(0, object : XExecutionStack.XStackFrameContainer {
            override fun addStackFrames(stackFrames: List<XStackFrame>, last: Boolean) {
                synchronized(acc) { acc += stackFrames; if (last || acc.size >= max) f.complete(acc.toList()) }
            }
            override fun errorOccurred(errorMessage: String) { synchronized(acc) { f.complete(acc.toList()) } }
        })
        return try { f.get(10, TimeUnit.SECONDS) } catch (e: Exception) { synchronized(acc) { acc.toList() } }
    }

    private fun text(frame: XStackFrame): String {
        val sb = StringBuilder()
        ReadAction.run<Throwable> {
            frame.customizeTextPresentation(object : ColoredTextContainer {
                override fun append(fragment: String, attributes: SimpleTextAttributes) { sb.append(fragment) }
            })
        }
        return sb.toString()
    }

    /** `at pkg.Class.method(Class.java:8)` as `Class.method`; other frames as they are. */
    private fun frameName(t: String): String {
        val m = Regex("^at ([\\w$.<>]+)\\(").find(t.trim()) ?: return t
        val parts = m.groupValues[1].split('.')
        return if (parts.size >= 2) parts.takeLast(2).joinToString(".") else m.groupValues[1]
    }

    /** A frame's file as a path OxIDE can open: a library's source copied out of its archive. */
    private fun sourcePath(file: VirtualFile): String? {
        if (file.isInLocalFileSystem) return file.path
        val doc = ReadAction.compute<com.intellij.openapi.editor.Document?, Throwable> {
            FileDocumentManager.getInstance().getDocument(file)
        } ?: return null
        val archive = file.path.substringBefore("!/").substringAfterLast('/')
        val inner = file.path.substringAfter("!/")
        val out = Paths.get(PathManager.getSystemPath(), "oxide-sources", archive, inner)
        Files.createDirectories(out.parent)
        if (!Files.exists(out)) {
            Files.writeString(out, doc.text)
            out.toFile().setReadOnly()
        }
        return out.toString()
    }

    override fun stackTrace(args: StackTraceArguments): CompletableFuture<StackTraceResponse> = async {
        val s = session ?: fail("Not attached")
        val stack = stacks[args.threadId] ?: s.suspendContext?.activeExecutionStack ?: fail("No such thread")
        val max = args.levels?.takeIf { it > 0 } ?: 200
        val list = stackFrames(stack, max).take(max)
        StackTraceResponse().apply {
            totalFrames = list.size
            stackFrames = list.map { fr ->
                val id = next.getAndIncrement()
                frames[id] = fr
                val pos = fr.sourcePosition
                StackFrame().apply {
                    this.id = id
                    name = frameName(text(fr))
                    line = (pos?.line ?: -1) + 1
                    column = if (pos != null) 1 else 0
                    pos?.file?.let { f -> sourcePath(f)?.let { p -> source = Source().apply { path = p; name = f.name } } }
                }
            }.toTypedArray()
        }
    }

    override fun scopes(args: ScopesArguments): CompletableFuture<ScopesResponse> = async {
        val frame = frames[args.frameId] ?: fail("No such frame")
        val ref = next.getAndIncrement()
        refs[ref] = frame
        ScopesResponse().apply {
            scopes = arrayOf(Scope().apply { name = "Locals"; variablesReference = ref; isExpensive = false })
        }
    }

    // ── Values ─────────────────────────────────────────────────────────
    private fun children(c: XValueContainer): List<Pair<String, Any>> {
        val f = CompletableFuture<List<Pair<String, Any>>>()
        val acc = mutableListOf<Pair<String, Any>>()
        fun done() = synchronized(acc) { f.complete(acc.toList()) }
        c.computeChildren(object : XCompositeNode {
            override fun addChildren(children: XValueChildrenList, last: Boolean) {
                synchronized(acc) {
                    for (g in children.topGroups) acc += g.name to g
                    for (v in children.topValues) acc += v.name to v
                    for (i in 0 until children.size()) acc += children.getName(i) to children.getValue(i)
                    for (g in children.bottomGroups) acc += g.name to g
                }
                if (last) done()
            }
            override fun tooManyChildren(remaining: Int) { done() }
            override fun setAlreadySorted(alreadySorted: Boolean) {}
            override fun setErrorMessage(errorMessage: String) { done() }
            override fun setErrorMessage(errorMessage: String, link: XDebuggerTreeNodeHyperlink?) { done() }
            override fun setMessage(message: String, icon: Icon?, attributes: SimpleTextAttributes, link: XDebuggerTreeNodeHyperlink?) {}
        })
        return try { f.get(10, TimeUnit.SECONDS) } catch (e: Exception) { synchronized(acc) { acc.toList() } }
    }

    private fun render(p: XValuePresentation): String {
        val sb = StringBuilder()
        p.renderValue(object : XValuePresentation.XValueTextRenderer {
            override fun renderValue(value: String) { sb.append(value) }
            override fun renderStringValue(value: String) { sb.append('"').append(value).append('"') }
            override fun renderNumericValue(value: String) { sb.append(value) }
            override fun renderKeywordValue(value: String) { sb.append(value) }
            override fun renderValue(value: String, key: com.intellij.openapi.editor.colors.TextAttributesKey) { sb.append(value) }
            override fun renderStringValue(value: String, additionalSpecialCharsToHighlight: String?, maxLength: Int) {
                sb.append('"').append(value).append('"')
            }
            override fun renderComment(comment: String) { sb.append(comment) }
            override fun renderSpecialSymbol(symbol: String) { sb.append(symbol) }
            override fun renderError(error: String) { sb.append(error) }
        })
        return sb.toString()
    }

    /** A value's presentation; a presentation still on its way is waited for a little. */
    private fun present(v: XValue): Shown {
        val f = CompletableFuture<Shown>()
        val latest = java.util.concurrent.atomic.AtomicReference<Shown?>(null)
        v.computePresentation(object : XValueNode {
            override fun setPresentation(icon: Icon?, type: String?, value: String, hasChildren: Boolean) {
                f.complete(Shown(value, type, hasChildren))
            }
            override fun setPresentation(icon: Icon?, presentation: XValuePresentation, hasChildren: Boolean) {
                val shown = Shown(render(presentation), presentation.type, hasChildren)
                latest.set(shown)
                // "Collecting data…" first, the value later.
                if (!presentation.isAsync && !presentation.isTemporary) f.complete(shown)
            }
            override fun setFullValueEvaluator(fullValueEvaluator: XFullValueEvaluator) {}
        }, XValuePlace.TREE)
        return try {
            f.get(3, TimeUnit.SECONDS)
        } catch (e: Exception) {
            latest.get() ?: Shown("…", null, false)
        }
    }

    /**
     * As IntelliJ's Variables view shows it: an object's type and id in
     * braces before its value (`{ArrayList@421} size = 1`), its type
     * without the id.
     */
    private fun javaStyle(s: Shown): Pair<String, String?> {
        val type = s.type ?: return s.value to null
        if (!type.contains('@')) return s.value to type
        return "{$type} ${s.value.trim()}".trim() to type.substringBefore('@')
    }

    private fun variable(name: String, item: Any): Variable = Variable().apply {
        this.name = name
        when (item) {
            is XValue -> {
                val shown = present(item)
                val (v, t) = javaStyle(shown)
                value = v
                type = t
                variablesReference = if (shown.hasChildren) next.getAndIncrement().also { refs[it] = item } else 0
            }
            is XValueGroup -> {
                value = ""
                variablesReference = next.getAndIncrement().also { refs[it] = item }
            }
            else -> value = item.toString()
        }
    }

    override fun variables(args: VariablesArguments): CompletableFuture<VariablesResponse> = async {
        val c = refs[args.variablesReference] ?: fail("No such variables")
        VariablesResponse().apply {
            variables = children(c).map { (n, item) -> variable(n, item) }.toTypedArray()
        }
    }

    override fun evaluate(args: EvaluateArguments): CompletableFuture<EvaluateResponse> = async {
        val s = session ?: fail("Not attached")
        val frame = args.frameId?.let { frames[it] } ?: s.currentStackFrame ?: fail("Not stopped")
        val evaluator: XDebuggerEvaluator = frame.evaluator ?: fail("Can't evaluate here")
        val f = CompletableFuture<XValue>()
        evaluator.evaluate(XExpressionImpl.fromText(args.expression), object : XDebuggerEvaluator.XEvaluationCallback {
            override fun evaluated(result: XValue) { f.complete(result) }
            override fun errorOccurred(errorMessage: String) { f.completeExceptionally(Exception(errorMessage)) }
        }, frame.sourcePosition)
        val value = try {
            f.get(30, TimeUnit.SECONDS)
        } catch (e: java.util.concurrent.ExecutionException) {
            fail(e.cause?.message ?: "Couldn't evaluate")
        }
        val shown = present(value)
        val (v, t) = javaStyle(shown)
        EvaluateResponse().apply {
            result = v
            type = t
            variablesReference = if (shown.hasChildren) next.getAndIncrement().also { refs[it] = value } else 0
        }
    }

    // ── Reloading changed classes (hot swap, D-480) ──────────────────────
    /**
     * The build's class folders under the project: Gradle's
     * `build/classes/<language>/<source set>`, Maven's `target/classes` and
     * `target/test-classes`.
     */
    private fun classFolders(): List<String> {
        val roots = ReadAction.compute<List<Path>, Throwable> {
            com.intellij.openapi.roots.ProjectRootManager.getInstance(project).contentRoots.map { it.toNioPath() }
        }
        val out = sortedSetOf<String>()
        val skip = setOf(".git", ".gradle", ".idea", "node_modules", "src")
        for (root in roots) {
            Files.walk(root, 6).use { paths ->
                paths.filter { Files.isDirectory(it) && it.none { part -> part.toString() in skip } }.forEach { d ->
                    val parent = d.parent ?: return@forEach
                    val grand = parent.parent
                    val gradle = grand?.fileName?.toString() == "classes" && grand.parent?.fileName?.toString() == "build"
                    val maven = parent.fileName?.toString() == "target" &&
                        (d.fileName.toString() == "classes" || d.fileName.toString() == "test-classes")
                    if (gradle || maven) out += d.toString()
                }
            }
        }
        return out.toList()
    }

    /**
     * Reload the classes the build changed since the session began (or the
     * last reload) into the running program, as IntelliJ's Reload Changed
     * Classes does. OxIDE builds first. Answers how many, and IntelliJ's
     * messages (a change the JVM can't take: a new method, a changed
     * signature).
     */
    @org.eclipse.lsp4j.jsonrpc.services.JsonRequest("reloadChangedClasses")
    fun reloadChangedClasses(args: Map<String, Any>?): CompletableFuture<Map<String, Any>> = async {
        val s = session ?: fail("Not attached")
        val ds = (s.debugProcess as? com.intellij.debugger.engine.JavaDebugProcess)?.debuggerSession
            ?: fail("Not a Java session")
        val messages = mutableListOf<String>()
        var errors = 0
        val progress = object : com.intellij.debugger.impl.HotSwapProgress(project) {
            override fun addMessage(session: com.intellij.debugger.impl.DebuggerSession?, type: Int, text: String) {
                if (type == com.intellij.util.ui.MessageCategory.ERROR) errors++
                synchronized(messages) { messages += text }
            }
            override fun setText(text: String) {}
            override fun setTitle(title: String) {}
            override fun setFraction(fraction: Double) {}
            override fun setDebuggerSession(session: com.intellij.debugger.impl.DebuggerSession?) {}
        }
        val folders = classFolders()
        val changed = com.intellij.debugger.impl.HotSwapManager.scanForModifiedClasses(
            listOf(ds), com.intellij.openapi.util.NotNullLazyValue.lazy { folders }, progress)
        val n = changed[ds]?.size ?: 0
        if (n > 0) com.intellij.debugger.impl.HotSwapManager.reloadModifiedClasses(changed, progress)
        log("reload: $n classes from ${folders.size} folders; ${messages.joinToString(" | ")}")
        mapOf("reloaded" to n, "messages" to messages.toList(), "failed" to (errors > 0))
    }

    // ── Running ────────────────────────────────────────────────────────
    /** The session, with `thread`'s top frame current (IntelliJ steps the current thread). */
    private fun control(thread: Int?, why: String?, f: (XDebugSession) -> Unit): CompletableFuture<Void> {
        val s = session ?: return CompletableFuture.failedFuture(ResponseErrorException(
            ResponseError(ResponseErrorCode.InvalidRequest, "Not attached", null)))
        val stack = thread?.let { stacks[it] }
        if (why != null) reason = why
        ApplicationManager.getApplication().invokeLater {
            val top = stack?.topFrame
            if (stack != null && top != null && stack != s.suspendContext?.activeExecutionStack) {
                s.setCurrentStackFrame(stack, top)
            }
            f(s)
        }
        return CompletableFuture.completedFuture(null)
    }

    override fun continue_(args: ContinueArguments): CompletableFuture<ContinueResponse> =
        control(null, null) { it.resume() }.thenApply { ContinueResponse().apply { allThreadsContinued = true } }

    override fun next(args: NextArguments): CompletableFuture<Void> = control(args.threadId, "step") { it.stepOver(false) }
    override fun stepIn(args: StepInArguments): CompletableFuture<Void> = control(args.threadId, "step") { it.stepInto() }
    override fun stepOut(args: StepOutArguments): CompletableFuture<Void> = control(args.threadId, "step") { it.stepOut() }
    override fun pause(args: PauseArguments): CompletableFuture<Void> = control(null, "pause") { it.pause() }

    override fun disconnect(args: DisconnectArguments?): CompletableFuture<Void> {
        session?.let { s -> ApplicationManager.getApplication().invokeLater { s.stop() } }
        return CompletableFuture.completedFuture(null)
    }

    override fun terminate(args: TerminateArguments?): CompletableFuture<Void> = disconnect(null)
}
