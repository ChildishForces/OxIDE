// What the core's errors and the Mac's refusals say, in plain words: the iOS
// app's (`Support/Words.swift`), for the device this runs on.

package com.childishforces.oxide.companion.support

import android.content.Context
import android.os.Build
import android.provider.Settings
import com.childishforces.oxide.companion.core.ByeReason
import com.childishforces.oxide.companion.core.CompanionException
import com.childishforces.oxide.companion.core.Refusal
import com.childishforces.oxide.companion.core.Scope

/** The device the app runs on. */
object Device {
    /** What the app calls it. */
    var name = "phone"
        private set

    /** What it's called on the Mac when it pairs. */
    var givenName = Build.MODEL
        private set

    fun install(context: Context) {
        if (context.resources.configuration.smallestScreenWidthDp >= 600) name = "tablet"
        givenName = Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
            ?.takeIf { it.isNotBlank() } ?: Build.MODEL
    }
}

/** An error of the app's own, in words the user can read. */
class PlainException(message: String) : Exception(message)

/** A sentence for the user. */
val Throwable.plainWords: String
    get() = when (this) {
        is CompanionException -> words
        else -> message ?: toString()
    }

private val CompanionException.words: String
    get() = when (this) {
        is CompanionException.BadInvite ->
            "That isn't an OxIDE pairing code. On your Mac, open Settings ▸ Tools ▸ Mobile Devices and click Pair a Device."
        is CompanionException.Expired ->
            "That pairing code has expired. Start pairing again on your Mac."
        is CompanionException.Unreachable ->
            "Couldn't reach your Mac. Check that it's awake, on the same network or VPN, and that Mobile Devices is on. ($why)"
        is CompanionException.WrongMac ->
            "Something answered at your Mac's address, but it isn't the Mac this ${Device.name} paired with. Nothing was sent."
        is CompanionException.Protocol ->
            "The connection was closed because of an unexpected message ($why)."
        is CompanionException.MacTooNew ->
            "OxIDE on your Mac is too new for this version of the app. Update this app to connect."
        is CompanionException.MacTooOld ->
            "OxIDE on your Mac is too old for this version of the app. Update OxIDE on your Mac to connect."
        is CompanionException.Closed -> reason.plainWords
        is CompanionException.Revoked -> "Your Mac revoked this ${Device.name}'s access."
        is CompanionException.Key ->
            "This ${Device.name}'s key for your Mac can't be used ($why). Forget the Mac in Settings and pair again."
        is CompanionException.Refused -> "Pairing was refused on the Mac."
        is CompanionException.Canceled -> "Canceled."
        is CompanionException.TimedOut -> "Your Mac didn't answer in time."
    }

val ByeReason.plainWords: String
    get() = when (this) {
        ByeReason.REVOKED -> "Your Mac revoked this ${Device.name}'s access."
        ByeReason.TURNED_OFF -> "Mobile Devices was turned off on your Mac."
        ByeReason.QUITTING -> "OxIDE quit on your Mac."
        ByeReason.PAIRING_REFUSED -> "Pairing was refused on the Mac."
        ByeReason.PROTOCOL_ERROR -> "Your Mac closed the connection after an unexpected message."
        ByeReason.IDLE -> "The connection was idle for too long."
    }

val Refusal.plainWords: String
    get() = when (this) {
        is Refusal.Scope ->
            "This ${Device.name} isn't allowed to ${needed.plainWords}. You can allow it on your Mac in Settings ▸ Tools ▸ Mobile Devices."
        is Refusal.NotAllowed ->
            "OxIDE doesn't take this from a phone. For example, the session may be in a mode that skips approvals."
        is Refusal.BadSignature ->
            "Your Mac couldn't verify this ${Device.name}'s signature. Pair again."
        is Refusal.StaleNonce -> "It took too long to confirm. Try again."
        is Refusal.UnknownSession -> "That session is no longer open on your Mac."
        is Refusal.UnknownRequest -> "That was already answered, or is no longer waiting."
        is Refusal.RateLimited -> "Too many actions too quickly. Wait a moment and try again."
        is Refusal.Unsupported ->
            "OxIDE on your Mac is too old to do this. Update it, then try again."
        is Refusal.Failed -> "Your Mac couldn't do it: $message"
    }

private val Scope.plainWords: String
    get() = when (this) {
        Scope.WATCH -> "see sessions"
        Scope.ANSWER -> "answer cards and questions"
        Scope.PROMPT -> "send prompts or stop a turn"
        Scope.MODES -> "change modes, or drive a session in one that asks less, such as Auto"
        Scope.ALWAYS -> "allow always"
    }
