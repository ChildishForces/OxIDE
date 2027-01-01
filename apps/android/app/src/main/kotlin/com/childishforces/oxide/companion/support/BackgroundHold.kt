// How long the connection to the Mac outlives the app's time in front: a
// quick switch to another app doesn't reconnect (D-1797410369). Android
// freezes an app it has cached, and a frozen one can't answer the Mac, so the
// connection is closed first, awake for as long as that takes.

package com.childishforces.oxide.companion.support

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.PowerManager

class BackgroundHold(context: Context) {
    private val lock = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "OxideCompanion:mac-connection")
        .apply { setReferenceCounted(false) }
    private val handler = Handler(Looper.getMainLooper())

    var isHeld = false
        private set

    /** Keeps the app awake; [over] runs once the time is up, unless [end] comes first. */
    fun begin(over: () -> Unit) {
        end()
        isHeld = true
        lock.acquire(LENGTH + CLOSING)
        handler.postDelayed({
            isHeld = false
            over()
            // The connection says goodbye on a thread of its own.
            handler.postDelayed({ release() }, CLOSING)
        }, LENGTH)
    }

    /** The app is back, or nothing is left to keep open. */
    fun end() {
        handler.removeCallbacksAndMessages(null)
        isHeld = false
        release()
    }

    private fun release() {
        if (lock.isHeld) lock.release()
    }

    private companion object {
        /** The iOS app's. */
        const val LENGTH = 20_000L
        const val CLOSING = 500L
    }
}
