// The app lock (ADR 0026, "On the phone"; D-1797295529): the owner's
// fingerprint or face (with the phone's PIN, pattern or password as the
// system's fallback) once, when the app launches. It lasts until the app is
// closed: coming back from another app doesn't ask again.

package com.childishforces.oxide.companion.security

import android.app.Activity
import android.app.KeyguardManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.childishforces.oxide.companion.support.Development
import com.childishforces.oxide.companion.support.onMain
import java.lang.ref.WeakReference
import java.util.concurrent.CountDownLatch

class AppLock {
    sealed interface State {
        data object Locked : State
        data object Unlocking : State
        data object Unlocked : State

        /** The phone has no screen lock: the app's keys need one. */
        data object NoScreenLock : State
        data class Failed(val why: String) : State
    }

    var state by mutableStateOf<State>(State.Locked)
        private set

    fun unlock(activity: Activity) {
        if (state == State.Unlocking || state == State.Unlocked) return
        if (!activity.getSystemService(KeyguardManager::class.java).isDeviceSecure) {
            state = if (Development.ON) State.Unlocked else State.NoScreenLock
            return
        }
        state = State.Unlocking
        BiometricPrompt.Builder(activity)
            .setTitle("Unlock OxIDE Companion")
            .setAllowedAuthenticators(BIOMETRIC_STRONG or DEVICE_CREDENTIAL)
            .setConfirmationRequired(false)
            .build()
            .authenticate(CancellationSignal(), activity.mainExecutor, callback { ok, why ->
                state = if (ok) State.Unlocked else State.Failed(why)
            })
    }

    /** The app was closed: the next launch asks again. */
    fun lock() {
        state = State.Locked
    }
}

/** The owner's biometrics, asked for as an act is signed. */
object Presence {
    private var activity = WeakReference<Activity>(null)

    /** The activity in front, to ask over. */
    fun install(activity: Activity) {
        this.activity = WeakReference(activity)
    }

    /** Whether there's a biometric the act key can be used with. */
    val hasBiometrics: Boolean
        get() = activity.get()?.getSystemService(BiometricManager::class.java)
            ?.canAuthenticate(BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS

    /** Asks, and waits for the answer: called on one of Rust's threads. */
    fun confirm(reason: String): Boolean {
        val done = CountDownLatch(1)
        var confirmed = false
        onMain {
            val over = activity.get()
            if (over == null || over.isFinishing) {
                done.countDown()
                return@onMain
            }
            BiometricPrompt.Builder(over)
                .setTitle(reason)
                .setAllowedAuthenticators(BIOMETRIC_STRONG)
                .setNegativeButton("Cancel", over.mainExecutor) { _, _ -> done.countDown() }
                .build()
                .authenticate(CancellationSignal(), over.mainExecutor, callback { ok, _ ->
                    confirmed = ok
                    done.countDown()
                })
        }
        done.await()
        return confirmed
    }
}

private fun callback(done: (Boolean, String) -> Unit) = object : BiometricPrompt.AuthenticationCallback() {
    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = done(true, "")
    override fun onAuthenticationError(code: Int, why: CharSequence?) =
        done(false, why?.toString()?.takeIf { it.isNotBlank() } ?: "Not unlocked.")
}
