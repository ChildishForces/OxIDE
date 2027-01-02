// The paired Macs (ADR 0026): each one's pinned key fingerprint, name,
// addresses and scopes, encrypted, readable from the phone's first unlock and
// on this phone only (never in a backup). A file a Mac, so more than one can
// be paired.

package com.childishforces.oxide.companion.security

import android.content.Context
import com.childishforces.oxide.companion.core.PairedMac
import com.childishforces.oxide.companion.core.Scopes
import java.io.File
import java.util.Base64
import org.json.JSONArray
import org.json.JSONObject

data class StoredMac(
    /** The pairing's id: names its keys and its cache folder. */
    val id: String,
    val paired: PairedMac,
    /** In milliseconds since the Unix epoch, as is [lastReached]. */
    val pairedAt: Long,
    /** When the app last reached it: its cache expires 30 days after (D-1797200935). */
    val lastReached: Long,
) {
    val name: String get() = paired.name
    val fingerprint: ByteArray get() = paired.fingerprint
}

/** The app's own folders: private to it, and never in a backup. */
object Storage {
    lateinit var root: File
        private set

    fun install(context: Context) {
        root = context.noBackupFilesDir
    }
}

object MacStore {
    private val folder get() = File(Storage.root, "Macs")

    fun all(): List<StoredMac> =
        folder.listFiles().orEmpty().filter { it.extension == "mac" }
            .mapNotNull { f -> Vault.Always.read(f)?.let { runCatching { decode(it) }.getOrNull() } }
            .sortedBy { it.pairedAt }

    fun get(id: String): StoredMac? = all().firstOrNull { it.id == id }

    /** Throws when it can't be kept. */
    fun save(mac: StoredMac) = Vault.Always.write(file(mac.id), encode(mac))

    /** Erases the pin and what's kept with it. */
    fun delete(id: String) {
        file(id).delete()
    }

    private fun file(id: String) = File(folder, "$id.mac")

    private fun encode(mac: StoredMac): ByteArray {
        val s = mac.paired.scopes
        return JSONObject()
            .put("id", mac.id)
            .put("fingerprint", Base64.getEncoder().encodeToString(mac.fingerprint))
            .put("name", mac.name)
            .put("addresses", JSONArray(mac.paired.addresses))
            .put("watch", s.watch).put("answer", s.answer).put("prompt", s.prompt)
            .put("modes", s.modes).put("always", s.always)
            .put("pairedAt", mac.pairedAt)
            .put("lastReached", mac.lastReached)
            .toString().toByteArray()
    }

    private fun decode(bytes: ByteArray): StoredMac {
        val o = JSONObject(String(bytes))
        val addresses = o.getJSONArray("addresses")
        return StoredMac(
            id = o.getString("id"),
            paired = PairedMac(
                fingerprint = Base64.getDecoder().decode(o.getString("fingerprint")),
                name = o.getString("name"),
                addresses = List(addresses.length()) { addresses.getString(it) },
                scopes = Scopes(
                    watch = o.getBoolean("watch"), answer = o.getBoolean("answer"),
                    prompt = o.getBoolean("prompt"), modes = o.getBoolean("modes"),
                    always = o.getBoolean("always"))),
            pairedAt = o.getLong("pairedAt"),
            lastReached = o.getLong("lastReached"))
    }
}
