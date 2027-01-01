// Android 17 asks the user before an app reaches the local network, where the
// Mac usually is. Without it, a Mac on a VPN is still in reach, so the app
// connects either way, and says what's missing when it can't.

package com.childishforces.oxide.companion.support

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine

@SuppressLint("StaticFieldLeak") // The application's context.
object LocalNetwork {
    private var context: Context? = null
    private var launch: ((String) -> Unit)? = null
    private val waiting = mutableListOf<() -> Unit>()

    fun install(context: Context) {
        this.context = context.applicationContext
    }

    /** What shows the system's question: the activity's, while there is one. */
    fun attach(launch: ((String) -> Unit)?) {
        this.launch = launch
        if (launch == null) answered()
    }

    private val missing: Boolean
        get() = Build.VERSION.SDK_INT >= 37 &&
            context?.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) !=
            PackageManager.PERMISSION_GRANTED

    /** Asks for it if it isn't granted, and waits for the answer. */
    @SuppressLint("InlinedApi")
    suspend fun ask() {
        val launch = launch ?: return
        if (!missing) return
        suspendCancellableCoroutine { done ->
            waiting += { if (done.isActive) done.resume(Unit) }
            if (waiting.size == 1) launch(Manifest.permission.ACCESS_LOCAL_NETWORK)
        }
    }

    fun answered() {
        val told = waiting.toList()
        waiting.clear()
        told.forEach { it() }
    }

    /** [why] the Mac can't be reached, and that this may be the reason. */
    fun explain(why: String, unreachable: Boolean = true): String =
        if (unreachable && missing) {
            "$why This app isn't allowed to reach your local network: allow Nearby devices in Settings ▸ Apps ▸ OxIDE Companion ▸ Permissions."
        } else {
            why
        }
}
