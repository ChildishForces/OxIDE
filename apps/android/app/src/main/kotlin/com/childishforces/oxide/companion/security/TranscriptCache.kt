// The cache (ADR 0026, "On the phone"): the session list as the Mac last gave
// it, so it's there as soon as the app shows it (D-1797446961), and the
// transcripts of the sessions the user opened, with their messages' pictures
// (D-1797451023) and the videos played from them (`VideoCache`,
// D-1797941083). Encrypted by a key that works only while the phone is
// unlocked (`Vault.Unlocked`), kept out of backups, one folder a Mac. It's
// erased on revocation, on forgetting the Mac, and 30 days after the app last
// reached that Mac, checked before anything cached is shown (D-1797200935).
//
// Transcripts are written and read by the Rust core (`encodeTranscript`,
// `decodeTranscript`), so a cached one passes the same checks as one from the
// network.

package com.childishforces.oxide.companion.security

import com.childishforces.oxide.companion.core.Entry
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.SessionSummary
import com.childishforces.oxide.companion.core.decodeTranscript
import com.childishforces.oxide.companion.core.encodeTranscript
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

object TranscriptCache {
    /** How long a Mac's cache outlives the last time the app reached it. */
    val expiry: Long = TimeUnit.DAYS.toMillis(30)

    /**
     * Writes, in order and off the main thread. An erasure waits for those
     * asked for before it, so none lands after it.
     */
    val queue = Executors.newSingleThreadExecutor { Thread(it, "transcript-cache") }
    val dispatcher = queue.asCoroutineDispatcher()

    private val vault = Vault.Unlocked
    private val root get() = File(Storage.root, "Transcripts")

    fun folder(mac: String) = File(root, mac)

    private fun file(mac: String, ref: SessionRef): File {
        val digest = MessageDigest.getInstance("SHA-256")
            .digest("${ref.project}\u0000${ref.session}".toByteArray())
        return File(folder(mac), digest.joinToString("") { "%02x".format(it) } + ".transcript")
    }

    private fun index(mac: String) = File(folder(mac), "sessions")
    private fun collapsedFile(mac: String) = File(folder(mac), "collapsed")
    private fun thumbnailFile(mac: String, id: ULong) = File(folder(mac), "$id.thumbnail")

    /** Keeps an opened session's transcript. */
    fun store(mac: String, ref: SessionRef, entries: List<Entry>) = later {
        vault.write(file(mac, ref), encodeTranscript(entries))
    }

    /**
     * Keeps the session list, in place of the last one. The transcript of a
     * session no longer listed goes once it's [expiry] old (not at once: a Mac
     * that's starting lists only some for a moment).
     */
    fun store(mac: String, sessions: List<SessionSummary>) = later {
        vault.write(index(mac), encode(sessions).toByteArray())
        val listed = sessions.mapTo(mutableSetOf()) { file(mac, it.id).name }
        val now = System.currentTimeMillis()
        for (f in folder(mac).listFiles().orEmpty()) {
            // A picture that old goes too: it's asked for again if it's shown.
            val old = f.extension == "thumbnail" || (f.extension == "transcript" && f.name !in listed)
            if (old && now - f.lastModified() > expiry) f.delete()
        }
        // And videos not played for as long.
        VideoCache.expire(mac)
    }

    /** Keeps the picture of a message's media, as the Mac sent it. */
    fun store(mac: String, thumbnail: ULong, data: ByteArray) = later {
        vault.write(thumbnailFile(mac, thumbnail), data)
    }

    /** That picture, if it's kept. */
    suspend fun thumbnail(mac: String, id: ULong): ByteArray? =
        withContext(dispatcher) { vault.read(thumbnailFile(mac, id)) }

    fun load(mac: String, ref: SessionRef): List<Entry>? {
        val bytes = vault.read(file(mac, ref)) ?: return null
        return runCatching { decodeTranscript(bytes) }.getOrNull()
    }

    /** The session list as last kept for this Mac. */
    fun sessions(mac: String): List<SessionSummary> {
        val bytes = vault.read(index(mac)) ?: return emptyList()
        return runCatching { decode(String(bytes)) }.getOrDefault(emptyList())
    }

    /**
     * Keeps which projects the list shows collapsed. Here, not in the app's
     * preferences: their names are the Mac's, so they're erased with the rest.
     */
    fun storeCollapsed(mac: String, projects: Set<String>) = later {
        vault.write(collapsedFile(mac), JSONArray(projects.sorted()).toString().toByteArray())
    }

    fun collapsed(mac: String): Set<String> {
        val bytes = vault.read(collapsedFile(mac)) ?: return emptySet()
        return runCatching {
            JSONArray(String(bytes)).let { a -> List(a.length()) { a.getString(it) }.toSet() }
        }.getOrDefault(emptySet())
    }

    /** Erases everything cached for this Mac, before it returns. */
    fun erase(mac: String) {
        queue.submit {
            folder(mac).deleteRecursively()
            VideoCache.forget(mac)
        }.get()
    }

    /**
     * Erases the Mac's cache if the app hasn't reached it for 30 days. Call
     * before showing anything cached.
     */
    fun expire(mac: StoredMac, now: Long = System.currentTimeMillis()): Boolean {
        if (now - mac.lastReached <= expiry) return false
        erase(mac.id)
        return true
    }

    /**
     * Caches of Macs no longer paired (left by an erasure that was cut short
     * before the pin went, or by a crash).
     */
    fun eraseOrphans(keeping: Set<String>) {
        for (dir in root.listFiles().orEmpty()) if (dir.name !in keeping) erase(dir.name)
    }

    /** A cache that can't be written is only a cache. */
    private fun later(work: () -> Unit) = queue.execute { runCatching(work) }

    private fun encode(sessions: List<SessionSummary>): String = JSONArray(
        sessions.map {
            JSONObject()
                .put("project", it.id.project).put("session", it.id.session)
                .put("projectName", it.projectName).put("agent", it.agent).put("title", it.title)
                .put("state", it.state.name).put("waiting", it.waiting.toLong())
                .put("updated", it.updated.toLong())
        }).toString()

    private fun decode(text: String): List<SessionSummary> = JSONArray(text).let { a ->
        List(a.length()) { i ->
            val o = a.getJSONObject(i)
            SessionSummary(
                id = SessionRef(o.getString("project"), o.getString("session")),
                projectName = o.getString("projectName"), agent = o.getString("agent"),
                title = o.getString("title"), state = SessionState.valueOf(o.getString("state")),
                waiting = o.getLong("waiting").toUInt(), updated = o.getLong("updated").toULong())
        }
    }
}
