// A revocation's erasure (D-1797200935), resumable: the Mac's notice arrives
// over a connection that has just proved the Mac's pinned key, and the app
// then
//
//   1. stores a revocation marker for that Mac,
//   2. erases its cached transcripts,
//   3. acknowledges (`RevocationReceived`, sent by the core when step 2 is
//      done, if still connected),
//   4. erases its keys for that Mac and the Mac's pin,
//   5. clears the marker.
//
// On every start, before connecting anywhere or showing anything cached, it
// finishes any marked erasure; if it stopped before acknowledging and still
// has its keys, it reconnects once to acknowledge first.

package com.childishforces.oxide.companion.security

import com.childishforces.oxide.companion.core.ActOutcome
import com.childishforces.oxide.companion.core.Ask
import com.childishforces.oxide.companion.core.Choices
import com.childishforces.oxide.companion.core.CloseReason
import com.childishforces.oxide.companion.core.CompanionException
import com.childishforces.oxide.companion.core.Connection
import com.childishforces.oxide.companion.core.ConnectionListener
import com.childishforces.oxide.companion.core.Entry
import com.childishforces.oxide.companion.core.FileText
import com.childishforces.oxide.companion.core.OpenedFile
import com.childishforces.oxide.companion.core.Preview
import com.childishforces.oxide.companion.core.ProjectSummary
import com.childishforces.oxide.companion.core.QueuedPrompt
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionSummary
import com.childishforces.oxide.companion.support.blocking
import java.io.File

object Revocation {
    private val root get() = File(Storage.root, "Revocations")

    // Its name says which Mac; what's in it, whether the Mac was told. That's
    // no secret, and unencrypted it can't fail to be read.
    private fun file(mac: String) = File(root, "$mac.revoked")

    private fun write(mac: String, acknowledged: Boolean): Boolean = runCatching {
        root.mkdirs()
        file(mac).outputStream().use {
            it.write(if (acknowledged) 1 else 0)
            it.fd.sync()
        }
    }.isSuccess

    /**
     * Steps 1 and 2, on the connection's thread before the core acknowledges:
     * true when both are done, so it may.
     */
    fun begin(mac: String): Boolean {
        val marked = write(mac, acknowledged = false)
        TranscriptCache.erase(mac)
        return marked
    }

    /** Steps 4 and 5, once the connection has ended. */
    fun finish(mac: String, acknowledged: Boolean) {
        if (acknowledged && file(mac).exists()) write(mac, acknowledged = true)
        TranscriptCache.erase(mac)
        Keys.delete(mac)
        MacStore.delete(mac)
        file(mac).delete()
    }

    /** Finishes every marked erasure. Runs before anything else on start. */
    suspend fun resumeAll() {
        val pending = root.listFiles().orEmpty().filter { it.extension == "revoked" }
        for (mac in pending.map { it.nameWithoutExtension }) {
            TranscriptCache.erase(mac)
            var acknowledged = runCatching { file(mac).readBytes().firstOrNull() == 1.toByte() }.getOrDefault(false)
            val stored = MacStore.get(mac)
            if (!acknowledged && stored != null && Keys.exists(mac)) acknowledged = acknowledgeOnce(stored)
            finish(mac, acknowledged)
        }
    }

    /** Reconnects once so the Mac hears the acknowledgment it missed. */
    private suspend fun acknowledgeOnce(mac: StoredMac): Boolean {
        val result = blocking {
            Connection.connect(
                mac = mac.paired,
                channel = Keys.enclaveKey(KeyRole.Channel, mac.id, mac.name),
                act = Keys.enclaveKey(KeyRole.Act, mac.id, mac.name),
                listener = AcknowledgingListener(mac.id))
        }
        // Not revoked after all? The marker came from an authenticated
        // notice, so erase anyway; just don't stay connected.
        result.onSuccess { it.disconnect() }
        return (result.exceptionOrNull() as? CompanionException.Revoked)?.acknowledged ?: false
    }
}

/** The listener of the one reconnection that acknowledges a revocation. */
private class AcknowledgingListener(private val mac: String) : ConnectionListener {
    override fun projects(projects: List<ProjectSummary>) {}
    override fun asks(asks: List<Ask>) {}
    override fun previews(previews: List<Preview>) {}
    override fun picture(id: ULong, data: ByteArray) {}
    override fun files(files: List<OpenedFile>) {}
    override fun file(id: ULong, text: FileText) {}
    override fun thumbnail(session: SessionRef, media: ULong, data: ByteArray) {}
    override fun mediaRange(session: SessionRef, media: ULong, offset: ULong, size: ULong, data: ByteArray) {}
    override fun choices(session: SessionRef, model: Choices?, mode: Choices?) {}
    override fun queue(session: SessionRef, prompts: List<QueuedPrompt>, more: UInt) {}
    override fun sessions(sessions: List<SessionSummary>) {}
    override fun sessionChanged(summary: SessionSummary) {}
    override fun transcript(session: SessionRef, entries: List<Entry>, first: Boolean, last: Boolean) {}
    override fun entry(session: SessionRef, entry: Entry) {}
    override fun actResult(id: ULong, outcome: ActOutcome) {}
    override fun revoked(): Boolean = Revocation.begin(mac)
    override fun closed(reason: CloseReason) {}
}
