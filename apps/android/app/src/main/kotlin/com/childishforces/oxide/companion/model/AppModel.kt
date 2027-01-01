// The app's state: the paired Macs, the connection to the chosen one, its
// sessions and the transcripts the user opened, and acts on their way. The iOS
// app's `Model/AppModel.swift`, kept in step with it.
//
// The Rust core does the network; this keeps what the UI shows. Callbacks
// from the core arrive on its threads and are applied here on the main
// thread, in order (`onMain`). Each connection has a generation, so news
// from one that has since been replaced is dropped.

package com.childishforces.oxide.companion.model

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.childishforces.oxide.companion.core.ActKind
import com.childishforces.oxide.companion.core.ActOutcome
import com.childishforces.oxide.companion.core.Ask
import com.childishforces.oxide.companion.core.Choices
import com.childishforces.oxide.companion.core.CloseReason
import com.childishforces.oxide.companion.core.CompanionException
import com.childishforces.oxide.companion.core.Connection
import com.childishforces.oxide.companion.core.ConnectionListener
import com.childishforces.oxide.companion.core.Entry
import com.childishforces.oxide.companion.core.EntryBody
import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.FileText
import com.childishforces.oxide.companion.core.OpenedFile
import com.childishforces.oxide.companion.core.Preview
import com.childishforces.oxide.companion.core.PreviewChange
import com.childishforces.oxide.companion.core.ProjectSummary
import com.childishforces.oxide.companion.core.QueuedPrompt
import com.childishforces.oxide.companion.core.Refusal
import com.childishforces.oxide.companion.core.Scopes
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.SessionSummary
import com.childishforces.oxide.companion.security.KeyRole
import com.childishforces.oxide.companion.security.Keys
import com.childishforces.oxide.companion.security.MacStore
import com.childishforces.oxide.companion.security.Revocation
import com.childishforces.oxide.companion.security.StoredMac
import com.childishforces.oxide.companion.security.TranscriptCache
import com.childishforces.oxide.companion.support.BackgroundHold
import com.childishforces.oxide.companion.support.Device
import com.childishforces.oxide.companion.support.LocalNetwork
import com.childishforces.oxide.companion.support.blocking
import com.childishforces.oxide.companion.support.onMain
import com.childishforces.oxide.companion.support.plainWords
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

sealed interface LinkState {
    data object Idle : LinkState
    data object Connecting : LinkState
    data object Connected : LinkState

    /** Not connected; retrying after [retry] seconds. */
    data class Offline(val why: String, val retry: Int?) : LinkState

    val title: String
        get() = when (this) {
            Connected -> "Connected"
            Connecting, Idle -> "Connecting…"
            is Offline -> "Not connected"
        }
}

data class PendingAct(
    val session: SessionRef? = null,
    /** The card or question it answers. */
    val request: String? = null,
    val label: String,
    /** A prompt's text, given back to the composer if it isn't done. */
    val prompt: String? = null,
    /** Its pictures and videos: deleted once it's done, else given back. */
    val media: List<ComposerMedia> = emptyList(),
    /** A new session's: the prompt to send it once it's open. */
    val start: NewSession? = null,
    /** What it does shows by itself: no note when it's done. */
    val quiet: Boolean = false,
    /** It's about a prompt waiting in the session's queue. */
    val queued: Boolean = false,
)

/** A session's model and mode, and what this phone may choose instead. */
data class SessionChoices(val model: Choices?, val mode: Choices?)

/**
 * The prompts waiting in a session, the next first, and how many more there
 * are than those listed.
 */
data class SessionQueue(val prompts: List<QueuedPrompt>, val more: Int)

/** A picture of a preview, as the Mac last sent it. */
data class PreviewImage(
    val id: ULong,
    /** What it's a picture of: not shown for another file's preview. */
    val file: String,
    val image: ImageBitmap,
)

/** What the Mac sent to show of a message's picture or video. */
sealed interface Thumbnail {
    data class Image(val image: ImageBitmap) : Thumbnail

    /** It has none: the file is gone, or can't be read. */
    data object Missing : Thumbnail
}

/** A new session asked for from the New Session screen. */
data class NewSession(
    val project: String,
    val agent: String,
    /** In a git worktree of its own, not the project's folder. */
    val worktree: Boolean,
    val prompt: String,
)

/** How current the session list is. */
enum class Listing {
    /** Kept from an earlier connection. */
    Cached,

    /** The Mac's, kept current. */
    Live,

    /**
     * The Mac has no project open, so it lists none and can open none: what
     * it listed before.
     */
    NoProjects,
}

data class Message(val title: String, val text: String)

class AppModel(context: Context, private val scope: CoroutineScope, val toaster: Toaster) {
    /**
     * Set once every marked erasure has finished and the caches have been
     * checked: nothing is shown or connected before.
     */
    var ready by mutableStateOf(false)
        private set
    var macs by mutableStateOf<List<StoredMac>>(emptyList())
        private set
    var selected by mutableStateOf<String?>(null)
        private set
    var link by mutableStateOf<LinkState>(LinkState.Idle)
        private set
    var macName by mutableStateOf<String?>(null)
        private set
    var scopes by mutableStateOf(NO_SCOPES)
        private set

    /**
     * Every session the Mac remembers, the last used first: from the cache
     * until the Mac gives its list, and kept when it goes.
     */
    var sessions by mutableStateOf<List<SessionSummary>>(emptyList())
        private set

    /**
     * The projects, by name, whose sessions the list hides under their
     * heading: the chosen Mac's, kept with its cached list.
     */
    var collapsedProjects by mutableStateOf<Set<String>>(emptySet())
        private set

    /** Where [sessions] is from. */
    var listing by mutableStateOf(Listing.Cached)
        private set

    /**
     * The open projects, then the recent ones the Mac would open, and the
     * agents a new session there may use.
     */
    var projects by mutableStateOf<List<ProjectSummary>>(emptyList())
        private set

    /** What OxIDE asks before it does something for an agent, oldest first. */
    var asks by mutableStateOf<List<Ask>>(emptyList())
        private set

    /** What the projects' Preview windows show. */
    var previews by mutableStateOf<List<Preview>>(emptyList())
        private set

    /** The last picture of each project's preview: in memory only. */
    var pictures by mutableStateOf<Map<String, PreviewImage>>(emptyMap())
        private set

    /** A session this phone started: where to go once it's ready. */
    var onStarted: (SessionRef) -> Unit = {}

    /** The New Session screen's choices and prompt, kept if a start fails. */
    var newSession by mutableStateOf<NewSession?>(null)
        private set

    /** Why the last start didn't go, shown in the New Session screen while it's open. */
    var startFailure by mutableStateOf<String?>(null)

    /** The New Session screen is open. */
    var startScreenOpen = false

    /** Opened sessions' transcripts. */
    val transcripts = mutableStateMapOf<SessionRef, List<Entry>>()

    /**
     * The files agents opened on the Mac, oldest first, and the text of those
     * looked at here: in memory only.
     */
    var files by mutableStateOf<List<OpenedFile>>(emptyList())
        private set
    val fileTexts = mutableStateMapOf<ULong, FileText>()

    /** The pictures of messages' media, by id, while a session is open. */
    val thumbnails = mutableStateMapOf<ULong, Thumbnail>()

    /** The picture the gallery opens on; null closes it. */
    var viewedMedia by mutableStateOf<EntryMedia?>(null)

    /** What opened sessions may be switched to. */
    val choices = mutableStateMapOf<SessionRef, SessionChoices>()

    /** The prompts waiting in opened sessions, while connected. */
    val queues = mutableStateMapOf<SessionRef, SessionQueue>()

    /** Sessions showing cached transcripts, not live ones. */
    var cachedOnly by mutableStateOf<Set<SessionRef>>(emptySet())
        private set
    private val pending = mutableStateMapOf<ULong, PendingAct>()

    /**
     * Questions' forms being filled in, by request: kept here, as a row loses
     * its own state when it scrolls away.
     */
    val drafts = mutableStateMapOf<String, QuestionDraft>()
    var message by mutableStateOf<Message?>(null)
    internal var told = Told()

    /** Where a toast's link leads: a session, or the list (null). */
    var onGoTo: (SessionRef?) -> Unit = {}

    /** Prompts that weren't done, for the composer to show again. */
    val unsent = mutableStateMapOf<SessionRef, String>()

    /** The pictures and videos of a prompt that wasn't done. */
    val unsentMedia = mutableStateMapOf<SessionRef, List<ComposerMedia>>()

    private var connection by mutableStateOf<Connection?>(null)
    private var generation = 0
    private var reconnect: Job? = null
    private var failures = 0
    private var active = false
    private val hold = BackgroundHold(context)

    /** The connection was up when the app last left the front. */
    private var wasConnected = false
    private var quiet: Job? = null

    /**
     * Reconnecting after the app was away: for a moment ([QUIET_FOR]) the
     * screen keeps looking as it did, so a reconnection that goes well doesn't
     * flash. Acts still wait for the real connection.
     */
    var resuming by mutableStateOf(false)
        private set
    private val opened = mutableSetOf<SessionRef>()
    private val pages = mutableMapOf<SessionRef, List<Entry>>()

    /** Preview screens open: the Mac makes pictures only meanwhile. */
    private var previewScreens by mutableIntStateOf(0)

    /** Pictures asked for, by id: whose they are. */
    private val askedPictures = mutableMapOf<ULong, Preview>()

    /**
     * Open sessions whose transcript this connection has given: only of those
     * does the Mac send pictures.
     */
    private var live by mutableStateOf<Set<SessionRef>>(emptySet())

    /** The videos playing, by media id. */
    private val videos = mutableMapOf<ULong, VideoLoader>()

    /**
     * Messages' pictures to ask for, and those asked for, by id: a few at a
     * time, so a transcript full of them doesn't hold up the rest.
     */
    private val thumbnailQueue = ArrayDeque<Pair<ULong, SessionRef>>()
    private val askedThumbnails = mutableMapOf<ULong, SessionRef>()
    private val cacheWrites = mutableMapOf<SessionRef, Job>()
    private var listWrite: Job? = null

    /** The list changed since it was last written, or is being. */
    private var listUnsaved = false

    val mac: StoredMac? get() = macs.firstOrNull { it.id == selected }

    // MARK: Start

    /**
     * Finishes any marked erasure, expires old caches, and only then lets the
     * app show anything or connect (D-1797200935).
     */
    suspend fun start() {
        if (ready) return
        Revocation.resumeAll()
        macs = withContext(Dispatchers.IO) {
            ComposerMedia.discardAll()
            MacStore.all().also { all ->
                all.forEach { TranscriptCache.expire(it) }
                TranscriptCache.eraseOrphans(keeping = all.mapTo(mutableSetOf()) { it.id })
            }
        }
        selected = macs.firstOrNull()?.id
        showCachedList()
        ready = true
    }

    /** The app came to the front (and was unlocked). */
    fun activate() {
        active = true
        failures = 0
        hold.end()
        val mac = mac
        // Not checked since the app started, maybe long ago.
        if (connection == null && mac != null && TranscriptCache.expire(mac)) {
            sessions = emptyList()
            collapsedProjects = emptySet()
            transcripts.clear()
        }
        connection?.let { c ->
            // Kept open while the app was away. The network may have changed
            // under it, so ask the Mac now rather than at the next ping.
            c.check()
            // Nothing is written to the cache while the phone is locked.
            for (s in opened) if (transcripts[s] != null && s !in cachedOnly) cache(s)
            if (listUnsaved) cacheList()
            return
        }
        if (wasConnected) resumeQuietly()
        wasConnected = false
        connect()
    }

    /**
     * The app left the front: the connection stays open for a moment
     * ([BackgroundHold]), then closes, and opens again on return.
     */
    fun deactivate() {
        active = false
        reconnect?.cancel()
        reconnect = null
        endQuiet()
        wasConnected = link == LinkState.Connected
        if (connection != null || link == LinkState.Connecting) hold.begin(::release) else release()
    }

    private fun release() {
        dropConnection()
        link = LinkState.Idle
    }

    private fun resumeQuietly() {
        resuming = true
        quiet?.cancel()
        quiet = scope.launch {
            delay(QUIET_FOR)
            endQuiet()
        }
    }

    private fun endQuiet() {
        quiet?.cancel()
        quiet = null
        resuming = false
    }

    // MARK: Connecting

    /**
     * The connection as the screen shows it: still up for the moment a return
     * from the background takes ([resuming]).
     */
    val shownLink: LinkState get() = if (resuming) LinkState.Connected else link

    fun connect() {
        reconnect?.cancel()
        reconnect = null
        val mac = mac
        if (!active || !ready || mac == null || connection != null || link == LinkState.Connecting) return
        generation += 1
        val gen = generation
        link = LinkState.Connecting
        val listener = Listener(this, gen, mac.id)
        scope.launch {
            val result = blocking {
                Connection.connect(
                    mac = mac.paired,
                    channel = Keys.enclaveKey(KeyRole.Channel, mac.id, mac.name),
                    act = Keys.enclaveKey(KeyRole.Act, mac.id, mac.name),
                    listener = listener)
            }
            connected(result, gen, mac.id)
        }
    }

    private fun connected(result: Result<Connection>, gen: Int, id: String) {
        val c = result.getOrElse { e ->
            if (e is CompanionException.Revoked) {
                revoked(id, e.acknowledged)
            } else if (gen == generation) {
                retry(e.plainWords)
            }
            return
        }
        if (gen != generation || !(active || hold.isHeld)) {
            c.disconnect()
            return
        }
        connection = c
        failures = 0
        link = LinkState.Connected
        if (!active) wasConnected = true
        endQuiet()
        macName = c.macName()
        scopes = c.scopes()
        macs.firstOrNull { it.id == id }?.let { m ->
            val now = m.copy(
                paired = m.paired.copy(name = c.macName(), scopes = c.scopes()),
                lastReached = System.currentTimeMillis())
            runCatching { MacStore.save(now) }
            macs = macs.map { if (it.id == id) now else it }
        }
        if (!scopes.watch) {
            // No longer allowed to see them: nor what was kept.
            sessions = emptyList()
            collapsedProjects = emptySet()
            transcripts.clear()
            forgetThumbnails()
            toaster.clear()
            TranscriptCache.erase(id)
        }
        c.listSessions()
        for (s in opened) c.open(s)
        if (previewScreens > 0) c.watchPreviews(true)
    }

    private fun retry(why: String) {
        dropConnection()
        if (!active) {
            // Nothing left to keep open; the app connects on return.
            link = LinkState.Idle
            hold.end()
            return
        }
        // 1, 2, 4 … 60 seconds.
        val seconds = minOf(60, 1 shl minOf(failures, 6))
        failures += 1
        link = LinkState.Offline(LocalNetwork.explain(why), seconds)
        reconnect = scope.launch {
            delay(seconds * 1000L)
            connect()
        }
    }

    private fun dropConnection() {
        generation += 1
        connection?.disconnect()
        connection = null
        listing = Listing.Cached
        // Only what the Mac is asking now can be answered.
        asks = emptyList()
        choices.clear()
        queues.clear()
        files = emptyList()
        fileTexts.clear()
        previews = emptyList()
        // The Mac counts its pictures again when it starts again.
        pictures = emptyMap()
        askedPictures.clear()
        live = emptySet()
        videos.values.forEach { it.lost() }
        thumbnailQueue.clear()
        askedThumbnails.clear()
        // The next connection may have them.
        thumbnails.entries.filter { it.value == Thumbnail.Missing }.forEach { thumbnails.remove(it.key) }
        // Their outcomes would come from the connection just dropped.
        pending.clear()
    }

    fun retryNow() {
        failures = 0
        connect()
    }

    // MARK: From the core

    /** News of connection [gen]: dropped if it has been replaced. */
    private fun hear(gen: Int, work: () -> Unit) = onMain { if (gen == generation) work() }

    private fun took(id: ULong, data: ByteArray) {
        // Not one of a session closed meanwhile.
        if (askedThumbnails.remove(id) == null) return
        askThumbnails()
        if (data.isEmpty()) {
            thumbnails[id] = Thumbnail.Missing
            return
        }
        mac?.let { TranscriptCache.store(it.id, id, data) }
        scope.launch { show(id, data) }
    }

    private fun tookPreviews(list: List<Preview>) {
        previews = list
        pictures = pictures.filter { (project, held) ->
            list.any { it.project == project && it.file == held.file }
        }
        askPictures()
    }

    private fun tookPicture(id: ULong, data: ByteArray) {
        val of = askedPictures.remove(id) ?: return
        scope.launch {
            val image = decode(data) ?: return@launch
            if (previews.none { it.project == of.project && it.file == of.file }) return@launch
            // Not over a newer one that came first.
            if ((pictures[of.project]?.id ?: 0uL) > id) return@launch
            pictures = pictures + (of.project to PreviewImage(id, of.file, image))
        }
    }

    private fun tookTranscript(ref: SessionRef, entries: List<Entry>, first: Boolean, last: Boolean) {
        // It can't open sessions now: the empty one it answers with isn't the
        // session's.
        if (listing == Listing.NoProjects) return
        pages[ref] = (if (first) emptyList() else pages[ref].orEmpty()) + entries
        if (!last) return
        if (ref in opened) {
            live = live + ref
            resumePlaying(ref)
        }
        transcripts[ref] = pages.remove(ref).orEmpty()
        cachedOnly = cachedOnly - ref
        cache(ref)
    }

    private fun tookEntry(ref: SessionRef, entry: Entry) {
        (entry.body as? EntryBody.Question)?.let { if (it.answered != null) drafts.remove(it.request) }
        val list = transcripts[ref].orEmpty()
        val i = list.indexOfLast { it.id == entry.id }
        transcripts[ref] = if (i >= 0) list.toMutableList().also { it[i] = entry } else list + entry
        cache(ref)
    }

    private fun tookOutcome(id: ULong, outcome: ActOutcome) {
        val act = pending.remove(id)
        val done = outcome is ActOutcome.Done
        // Answered: gone now, not only once the Mac's list comes.
        if (done && act?.request != null) asks = asks.filter { it.id != act.request }
        if (!done && act?.prompt != null && act.session != null) {
            unsent[act.session] = act.prompt
            if (act.media.isNotEmpty()) unsentMedia[act.session] = act.media
        } else {
            act?.media?.forEach { it.discard() }
        }
        act?.start?.let {
            finishStart(it, outcome)
            return
        }
        when (outcome) {
            is ActOutcome.Done -> if (act?.quiet != true) toastSent(act)
            is ActOutcome.Refused -> message = Message(
                "Not done",
                if (outcome.reason is Refusal.UnknownRequest && act?.queued == true) {
                    "That message is no longer in the queue as it was: it was sent, changed or removed."
                } else {
                    outcome.reason.plainWords
                })
            is ActOutcome.NotSent ->
                if (outcome.message != CANCELED) message = Message("Not sent", outcome.message)
            is ActOutcome.Unanswered -> message = Message(
                "No answer",
                "The connection closed before your Mac answered. Check the session to see whether it was done.")
        }
    }

    private fun closed(reason: CloseReason) {
        connection = null
        listing = Listing.Cached
        when (reason) {
            is CloseReason.Revoked -> revoked(mac?.id.orEmpty(), reason.acknowledged)
            is CloseReason.Disconnected -> link = LinkState.Idle
            is CloseReason.Bye -> retry(reason.reason.plainWords)
            is CloseReason.Lost -> retry(reason.message)
        }
    }

    /**
     * A new session's outcome: open it, and send it its first prompt; or say
     * why not, keeping the screen's choices and prompt.
     */
    private fun finishStart(start: NewSession, outcome: ActOutcome) {
        val why = when (outcome) {
            is ActOutcome.Done -> {
                val session = outcome.session
                if (session != null) {
                    newSession = null
                    startFailure = null
                    onStarted(session)
                    val text = start.prompt.trim()
                    if (text.isNotEmpty()) {
                        act(ActKind.Prompt(text, emptyList()), session, label = "Prompt")
                    } else {
                        toastStarted(start)
                    }
                    return
                }
                "Your Mac didn't say which session it started."
            }
            is ActOutcome.Refused -> outcome.reason.plainWords
            is ActOutcome.NotSent -> if (outcome.message == CANCELED) return else outcome.message
            is ActOutcome.Unanswered ->
                "The connection closed before your Mac answered. Check the session list to see whether it started."
        }
        if (startScreenOpen) startFailure = why else message = Message("Session not started", why)
    }

    /**
     * The Mac revoked this device: the cache is already gone (the core asked
     * before acknowledging); now the keys and the pin.
     */
    private fun revoked(id: String, acknowledged: Boolean) {
        dropConnection()
        val name = macs.firstOrNull { it.id == id }?.name ?: "Your Mac"
        Revocation.finish(id, acknowledged)
        forgetLocally(id)
        message = Message(
            "Access revoked",
            "$name revoked this ${Device.name}'s access. Its keys and cached transcripts have been erased from this ${Device.name}. To use it again, pair again.")
    }

    /** The core is about to acknowledge a revocation: drop what's shown. */
    private fun revoking() {
        listWrite?.cancel()
        cacheWrites.values.forEach { it.cancel() }
        toaster.clear()
        forgetShown()
        opened.clear()
    }

    // MARK: Pairing and forgetting

    fun paired(stored: StoredMac) {
        // Pairing the same Mac again replaces the old pairing here.
        for (old in macs) {
            if (old.fingerprint.contentEquals(stored.fingerprint) && old.id != stored.id) erase(old.id)
        }
        macs = MacStore.all()
        select(stored.id)
    }

    fun select(id: String) {
        if (id == selected) return
        dropConnection()
        selected = id
        resetShown()
        showCachedList()
        link = LinkState.Idle
        connect()
    }

    /**
     * Forgets a Mac on this phone: its cache, keys and pin. (The Mac still
     * lists this phone until it's forgotten there too.)
     */
    fun forget(id: String) {
        if (id == selected) dropConnection()
        erase(id)
    }

    private fun erase(id: String) {
        TranscriptCache.erase(id)
        Keys.delete(id)
        MacStore.delete(id)
        forgetLocally(id)
    }

    private fun forgetLocally(id: String) {
        macs = macs.filter { it.id != id }
        if (selected == id) {
            selected = macs.firstOrNull()?.id
            resetShown()
            showCachedList()
            link = LinkState.Idle
            connect()
        }
    }

    private fun resetShown() {
        endQuiet()
        wasConnected = false
        listWrite?.cancel()
        listUnsaved = false
        cacheWrites.values.forEach { it.cancel() }
        cacheWrites.clear()
        toaster.clear()
        told = Told()
        forgetShown()
        newSession = null
        cachedOnly = emptySet()
        opened.clear()
        pending.clear()
        macName = null
    }

    private fun forgetShown() {
        sessions = emptyList()
        collapsedProjects = emptySet()
        projects = emptyList()
        asks = emptyList()
        files = emptyList()
        fileTexts.clear()
        previews = emptyList()
        pictures = emptyMap()
        transcripts.clear()
        queues.clear()
        forgetThumbnails()
        drafts.clear()
    }

    // MARK: Sessions

    /**
     * The sessions to list: as the Mac last gave them, while connecting too.
     * Once it can't be reached, or has no project open, what they were doing
     * is no longer known, so it isn't said.
     */
    val listed: List<SessionSummary>
        get() = if (link is LinkState.Offline || listing == Listing.NoProjects) {
            sessions.map { it.copy(state = SessionState.IDLE, waiting = 0u) }
        } else {
            sessions
        }

    fun summary(ref: SessionRef): SessionSummary? = sessions.firstOrNull { it.id == ref }

    /** The chosen Mac's list as last kept, if it hasn't expired. */
    private fun showCachedList() {
        listing = Listing.Cached
        val mac = mac ?: return
        if (TranscriptCache.expire(mac)) return
        sessions = TranscriptCache.sessions(mac.id)
        collapsedProjects = TranscriptCache.collapsed(mac.id)
    }

    /** Collapses a project in the session list, or shows its sessions again. */
    fun toggleCollapsed(project: String) {
        collapsedProjects =
            if (project in collapsedProjects) collapsedProjects - project else collapsedProjects + project
        mac?.let { TranscriptCache.storeCollapsed(it.id, collapsedProjects) }
    }

    private fun changed(s: SessionSummary) {
        val known = sessions.any { it.id == s.id }
        took(if (known) sessions.map { if (it.id == s.id) s else it } else sessions + s)
    }

    /** The Mac's list, as it now is. */
    private fun took(list: List<SessionSummary>) {
        if (list.isEmpty() && projects.isEmpty() && scopes.watch) {
            // Its last window closed (it may be quitting): the sessions are
            // still there, to be listed again when one opens.
            listing = Listing.NoProjects
            return
        }
        val back = listing == Listing.NoProjects
        listing = Listing.Live
        val old = sessions
        sessions = list.sortedByDescending { it.updated }
        toastChanges(old)
        cacheList()
        if (back) for (s in opened) connection?.open(s)
    }

    /**
     * Writes the session list to the cache, a moment after its last change.
     * Not while the phone may be locked (its files can't be written then): on
     * return.
     */
    private fun cacheList() {
        listUnsaved = true
        listWrite?.cancel()
        val id = mac?.id
        if (!active || id == null) return
        listWrite = scope.launch {
            delay(1000)
            if (!active || selected != id) return@launch
            listUnsaved = false
            TranscriptCache.store(id, sessions)
        }
    }

    /** [ref]'s chat is on the screen. */
    fun isOpen(ref: SessionRef): Boolean = ref in opened
    val hasOpenSession: Boolean get() = opened.isNotEmpty()

    fun open(ref: SessionRef) {
        opened += ref
        toastsRead(ref)
        val mac = mac
        if (transcripts[ref] == null && mac != null && !TranscriptCache.expire(mac)) {
            TranscriptCache.load(mac.id, ref)?.let {
                transcripts[ref] = it
                cachedOnly = cachedOnly + ref
            }
        }
        connection?.open(ref)
    }

    fun close(ref: SessionRef) {
        opened -= ref
        live = live - ref
        queues.remove(ref)
        thumbnailQueue.removeAll { it.second == ref }
        askedThumbnails.entries.removeAll { it.value == ref }
        // Kept in the cache, not in memory.
        if (opened.isEmpty()) thumbnails.clear()
        connection?.close(ref)
    }

    /**
     * Writes an opened session's transcript to the cache, a moment after its
     * last change.
     */
    private fun cache(ref: SessionRef) {
        val id = mac?.id ?: return
        if (ref !in opened) return
        cacheWrites.remove(ref)?.cancel()
        cacheWrites[ref] = scope.launch {
            delay(1000)
            transcripts[ref]?.let { TranscriptCache.store(id, ref, it) }
        }
    }

    // MARK: Acts

    val canAct: Boolean get() = connection != null && link == LinkState.Connected

    /**
     * Sends an act: the core asks the Mac for a nonce, the act key signs, and
     * the outcome comes back as news.
     */
    fun act(
        kind: ActKind, session: SessionRef?, request: String? = null, label: String,
        media: List<ComposerMedia> = emptyList(), quiet: Boolean = false,
    ) {
        val connection = connection
        if (connection == null) {
            message = NOT_CONNECTED
            // Sent as the connection went: the prompt isn't lost with it.
            if (kind is ActKind.Prompt && session != null) {
                unsent[session] = kind.text
                if (media.isNotEmpty()) unsentMedia[session] = media
            }
            return
        }
        val id = connection.act(session, kind)
        pending[id] = PendingAct(
            session = session, request = request, label = label,
            prompt = (kind as? ActKind.Prompt)?.text ?: (kind as? ActKind.EditQueued)?.text,
            media = media, quiet = quiet,
            queued = kind is ActKind.EditQueued || kind is ActKind.SendQueued || kind is ActKind.RemoveQueued)
    }

    // MARK: Queued prompts

    /**
     * Whether [ref]'s agent has a turn under way, its waiting for an answer
     * included.
     */
    fun isWorking(ref: SessionRef): Boolean =
        summary(ref)?.state.let { it == SessionState.WORKING || it == SessionState.WAITING }

    fun editQueued(id: ULong, text: String, session: SessionRef) =
        act(ActKind.EditQueued(id, text), session, queuedRequest(id), "Edit", quiet = true)

    fun sendQueued(q: QueuedPrompt, session: SessionRef) =
        act(ActKind.SendQueued(q.id), session, queuedRequest(q.id), "Send Now", quiet = true)

    fun removeQueued(q: QueuedPrompt, session: SessionRef) =
        act(ActKind.RemoveQueued(q.id), session, queuedRequest(q.id), "Remove", quiet = true)

    fun isChanging(queued: ULong): Boolean = isPending(queuedRequest(queued))

    private fun queuedRequest(id: ULong) = "queued:$id"

    /** What's asked for session [ref]'s agent. */
    fun asksOf(ref: SessionRef): List<Ask> = asks.filter { it.session == ref }

    /** What's asked by no session listed: an MCP client of its own. */
    val otherAsks: List<Ask> get() = asks.filter { a -> sessions.none { it.id == a.session } }

    fun answer(ask: Ask, allow: Boolean) = act(
        ActKind.AnswerAsk(ask.project, ask.id, allow), null, ask.id,
        (if (allow) ask.allow else ask.refuse) ?: "Answer")

    // MARK: Files agents opened

    /** Those session [ref]'s agent opened, the last one first. */
    fun filesOf(ref: SessionRef): List<OpenedFile> = files.filter { it.session == ref }.asReversed()

    /** Those of no session listed (an MCP client of its own), likewise. */
    val otherFiles: List<OpenedFile>
        get() = files.filter { f -> sessions.none { it.id == f.session } }.asReversed()

    fun readFile(id: ULong) {
        if (fileTexts[id] == null) connection?.getFile(id)
    }

    // MARK: Messages' pictures

    /** Whether the Mac can be asked for the pictures in [ref]'s messages. */
    fun isLive(ref: SessionRef): Boolean = ref in live

    /**
     * The picture of a message's media that came into view: from the cache,
     * else asked of the Mac.
     */
    suspend fun loadThumbnail(id: ULong, ref: SessionRef) {
        val mac = mac ?: return
        if (thumbnails[id] != null) return
        TranscriptCache.thumbnail(mac.id, id)?.let { if (show(id, it)) return }
        if (ref !in live || thumbnails[id] != null || id in askedThumbnails ||
            thumbnailQueue.any { it.first == id }
        ) return
        thumbnailQueue += id to ref
        askThumbnails()
    }

    private fun forgetThumbnails() {
        thumbnails.clear()
        viewedMedia = null
    }

    private fun askThumbnails() {
        val connection = connection ?: return
        while (askedThumbnails.size < THUMBNAILS_AT_ONCE && thumbnailQueue.isNotEmpty()) {
            val (id, session) = thumbnailQueue.removeFirst()
            askedThumbnails[id] = session
            connection.getThumbnail(session, id)
        }
    }

    /**
     * Decodes a picture off the main thread, and shows it if the same Mac's
     * sessions are still open; false if it isn't a picture.
     */
    private suspend fun show(id: ULong, data: ByteArray): Boolean {
        val of = selected
        val image = decode(data)
        if (selected != of || opened.isEmpty()) return true
        thumbnails[id] = image?.let { Thumbnail.Image(it) } ?: Thumbnail.Missing
        return image != null
    }

    private suspend fun decode(data: ByteArray): ImageBitmap? = withContext(Dispatchers.Default) {
        BitmapFactory.decodeByteArray(data, 0, data.size)?.also { it.prepareToDraw() }?.asImageBitmap()
    }

    // MARK: Messages' videos

    /** The most a range of a video is, in bytes. */
    val mediaChunk: Long get() = connection?.mediaChunk()?.toLong() ?: (512L shl 10)

    /**
     * Asks the Mac for a range of a video; false when it can't be asked now
     * (asked again once the session is live: [resumePlaying]).
     */
    fun getMedia(session: SessionRef, media: ULong, offset: Long, len: Long): Boolean {
        val connection = connection ?: return false
        if (session !in live) return false
        connection.getMedia(session, media, offset.toULong(), len.toUInt())
        return true
    }

    fun play(loader: VideoLoader) {
        videos[loader.media.id] = loader
    }

    fun stopPlaying(loader: VideoLoader) {
        videos.remove(loader.media.id, loader)
    }

    /** The session's videos ask again for what they still need. */
    private fun resumePlaying(ref: SessionRef) {
        for (v in videos.values) if (v.session == ref) v.resume()
    }

    // MARK: Models and modes

    fun setModel(id: String, session: SessionRef) =
        act(ActKind.SetModel(id), session, choiceRequest(session), "Model", quiet = true)

    fun setMode(id: String, session: SessionRef) =
        act(ActKind.SetMode(id), session, choiceRequest(session), "Mode", quiet = true)

    fun isChoosing(session: SessionRef): Boolean = isPending(choiceRequest(session))

    private fun choiceRequest(s: SessionRef) = "choice:${s.project}:${s.session}"

    // MARK: Previews

    fun previewOf(project: String): Preview? = previews.firstOrNull { it.project == project }

    /** A preview's screen opened or closed. */
    fun watchPreviews(on: Boolean) {
        previewScreens = maxOf(0, previewScreens + if (on) 1 else -1)
        if (previewScreens == (if (on) 1 else 0)) connection?.watchPreviews(on)
        askPictures()
    }

    /** Asks for the pictures not here yet, while a preview's screen is open. */
    private fun askPictures() {
        val connection = connection ?: return
        if (previewScreens == 0) return
        for (p in previews) {
            val id = p.picture?.id ?: continue
            if (pictures[p.project]?.id == id || id in askedPictures) continue
            // Only its newest is wanted.
            askedPictures.values.removeAll { it.project == p.project }
            askedPictures[id] = p
            connection.getPicture(id)
        }
    }

    /** Changes what the Mac's Preview window shows. */
    fun change(preview: Preview, change: PreviewChange) = act(
        ActKind.ChangePreview(preview.project, preview.file, change), null,
        previewRequest(preview.project), "Preview", quiet = true)

    fun isChangingPreview(project: String): Boolean = isPending(previewRequest(project))

    private fun previewRequest(project: String) = "preview:$project"

    // MARK: New sessions

    /** The projects a session may be started in: those with an agent that can start. */
    val startable: List<ProjectSummary> get() = projects.filter { it.agents.isNotEmpty() }

    /** Whether this phone may start a session now. */
    val canStart: Boolean get() = canAct && offersStart

    /** Whether to show New Session: kept in place while [resuming]. */
    val offersStart: Boolean
        get() = (link == LinkState.Connected || resuming) && scopes.prompt && startable.isNotEmpty()

    /**
     * Asks the Mac for a new session; it's opened once the agent has started
     * it, and sent `start.prompt` if there is one.
     */
    fun start(start: NewSession) {
        val connection = connection
        if (connection == null) {
            message = NOT_CONNECTED
            return
        }
        newSession = start
        startFailure = null
        val id = connection.act(null, ActKind.NewSession(start.project, start.agent, start.worktree))
        pending[id] = PendingAct(label = "New session", start = start)
    }

    /** A new session is on its way. */
    val isStarting: Boolean get() = pending.values.any { it.start != null }

    fun isPending(request: String): Boolean = pending.values.any { it.request == request }

    fun isPending(session: SessionRef): Boolean =
        pending.values.any { it.session == session && it.request == null }

    /**
     * The core's listener for one connection: hands everything to the model
     * on the main thread, except the revocation's first steps, which happen
     * here before the core acknowledges.
     */
    private class Listener(
        private val model: AppModel, private val gen: Int, private val mac: String,
    ) : ConnectionListener {
        private fun tell(work: AppModel.() -> Unit) = model.hear(gen) { model.work() }

        override fun projects(projects: List<ProjectSummary>) = tell { this.projects = projects }
        override fun asks(asks: List<Ask>) = tell {
            this.asks = asks
            toastAsks()
        }
        override fun files(files: List<OpenedFile>) = tell {
            this.files = files
            fileTexts.keys.filter { id -> files.none { it.id == id } }.forEach { fileTexts.remove(it) }
        }
        override fun file(id: ULong, text: FileText) = tell {
            if (files.any { it.id == id }) fileTexts[id] = text
        }
        override fun thumbnail(session: SessionRef, media: ULong, data: ByteArray) = tell { took(media, data) }
        override fun mediaRange(session: SessionRef, media: ULong, offset: ULong, size: ULong, data: ByteArray) =
            tell { videos[media]?.received(offset.toLong(), size.toLong(), data) }
        override fun choices(session: SessionRef, model: Choices?, mode: Choices?) =
            tell { choices[session] = SessionChoices(model, mode) }
        override fun queue(session: SessionRef, prompts: List<QueuedPrompt>, more: UInt) = tell {
            // Not of one closed meanwhile: it's told again when opened.
            if (session in opened) queues[session] = SessionQueue(prompts, more.toInt())
        }
        override fun previews(previews: List<Preview>) = tell { tookPreviews(previews) }
        override fun picture(id: ULong, data: ByteArray) = tell { tookPicture(id, data) }
        override fun sessions(sessions: List<SessionSummary>) = tell { took(sessions) }
        override fun sessionChanged(summary: SessionSummary) = tell { changed(summary) }
        override fun transcript(session: SessionRef, entries: List<Entry>, first: Boolean, last: Boolean) =
            tell { tookTranscript(session, entries, first, last) }
        override fun entry(session: SessionRef, entry: Entry) = tell { tookEntry(session, entry) }
        override fun actResult(id: ULong, outcome: ActOutcome) = tell { tookOutcome(id, outcome) }
        override fun closed(reason: CloseReason) = tell { closed(reason) }

        override fun revoked(): Boolean {
            tell { revoking() }
            return Revocation.begin(mac)
        }
    }

    private companion object {
        const val QUIET_FOR = 1500L
        const val THUMBNAILS_AT_ONCE = 4

        /** What the core says of an act whose biometric check was canceled. */
        const val CANCELED = "Canceled."
        val NO_SCOPES = Scopes(watch = false, answer = false, prompt = false, modes = false, always = false)
        val NOT_CONNECTED = Message("Not connected", "Your Mac can't be reached right now.")
    }
}
