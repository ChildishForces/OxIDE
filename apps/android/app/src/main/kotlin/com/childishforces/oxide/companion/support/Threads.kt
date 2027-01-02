// The core's callbacks arrive on its threads, one after another, and must
// reach the model in that order; its calls that block (connecting, pairing)
// run on a thread of their own, never on the main one.

package com.childishforces.oxide.companion.support

import android.os.Handler
import android.os.Looper
import kotlin.concurrent.thread
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine

private val main = Handler(Looper.getMainLooper())

/** Runs [work] on the main thread, in order with everything else posted there. */
fun onMain(work: () -> Unit) {
    main.post(work)
}

/** Runs [work], which may block for minutes, on a thread of its own. */
suspend fun <T> blocking(work: () -> T): Result<T> = suspendCancellableCoroutine { done ->
    thread(name = "companion-call") {
        val result = runCatching(work)
        onMain { if (done.isActive) done.resume(result) }
    }
}
