// Pairing with a Mac (ADR 0026, "Pairing"): the invite from its QR code
// (scanned with the camera), new keys for this pairing, the exchange in the
// core, the six-digit code to compare, and Pair on the Mac.

package com.childishforces.oxide.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.childishforces.oxide.companion.core.CompanionException
import com.childishforces.oxide.companion.core.PairedMac
import com.childishforces.oxide.companion.core.Pairing
import com.childishforces.oxide.companion.core.PairingListener
import com.childishforces.oxide.companion.security.KeyRole
import com.childishforces.oxide.companion.security.Keys
import com.childishforces.oxide.companion.security.MacStore
import com.childishforces.oxide.companion.security.StoredMac
import com.childishforces.oxide.companion.support.Device
import com.childishforces.oxide.companion.support.LocalNetwork
import com.childishforces.oxide.companion.support.blocking
import com.childishforces.oxide.companion.support.onMain
import com.childishforces.oxide.companion.support.plainWords
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

class PairingModel(private val app: AppModel, private val scope: CoroutineScope) {
    sealed interface Step {
        data object Scanning : Step
        data object Connecting : Step

        /** The code to compare with the Mac's. */
        data class Code(val code: String, val mac: String) : Step
        data class Failed(val why: String) : Step
        data object Done : Step
    }

    var step by mutableStateOf<Step>(Step.Scanning)
        private set
    private var pairing: Pairing? = null
    private var id: String? = null

    /** Starts pairing from a scanned invite's text. */
    fun begin(text: String) {
        if (step != Step.Scanning) return
        val pairing = try {
            Pairing(text)
        } catch (e: CompanionException) {
            step = Step.Failed(e.plainWords)
            return
        }
        val id = UUID.randomUUID().toString()
        this.pairing = pairing
        this.id = id
        step = Step.Connecting
        val listener = object : PairingListener {
            override fun code(code: String, macName: String) = onMain {
                if (this@PairingModel.id == id && step == Step.Connecting) step = Step.Code(code, macName)
            }
        }
        scope.launch {
            LocalNetwork.ask()
            // Canceled while the system asked.
            if (this@PairingModel.id != id) return@launch
            val result = blocking {
                Keys.create(id)
                pairing.run(
                    name = Device.givenName,
                    channel = Keys.enclaveKey(KeyRole.Channel, id, "your Mac"),
                    act = Keys.enclaveKey(KeyRole.Act, id, "your Mac"),
                    listener = listener)
            }
            finished(result, id)
        }
    }

    private fun finished(result: Result<PairedMac>, id: String) {
        if (this.id != id) {
            // Canceled: its keys may have been made since.
            Keys.delete(id)
            return
        }
        // Finished either way: leaving the screen now cancels nothing.
        this.id = null
        pairing = null
        result.onSuccess { paired ->
            val now = System.currentTimeMillis()
            val stored = StoredMac(id, paired, pairedAt = now, lastReached = now)
            try {
                MacStore.save(stored)
            } catch (e: Exception) {
                Keys.delete(id)
                step = Step.Failed("Couldn't keep the pairing on this ${Device.name} (${e.message ?: e}).")
                return
            }
            step = Step.Done
            app.paired(stored)
        }.onFailure { e ->
            Keys.delete(id)
            step = if (e is CompanionException.Canceled) {
                Step.Scanning
            } else {
                Step.Failed(LocalNetwork.explain(e.plainWords, e is CompanionException.Unreachable))
            }
        }
    }

    /**
     * Ends a pairing in progress (its keys go with it); does nothing once it
     * has finished.
     */
    fun cancel() {
        val id = id ?: return
        pairing?.cancel()
        pairing = null
        Keys.delete(id)
        this.id = null
        step = Step.Scanning
    }

    /** Scan Again, after a failure. */
    fun again() {
        step = Step.Scanning
    }
}
