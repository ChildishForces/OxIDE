package com.childishforces.oxide.companion.support

import android.content.Intent

/**
 * DEBUG BUILDS ONLY: what lets the app be developed on an emulator. A release
 * is built with `src/release`'s, which does none of it.
 *
 * - With no screen lock, the app opens unlocked.
 * - With no fingerprint enrolled, the act key is made without a biometric
 *   gate, and keys may be kept in software.
 * - `adb shell am start -n com.childishforces.oxide.companion/.MainActivity
 *   -e pairInvite "'oxide-companion:pair?…'"` pairs with an invite as if the
 *   camera had scanned it. An emulator reaches the Mac it runs on at
 *   10.0.2.2.
 */
object Development {
    const val ON = true

    fun invite(intent: Intent?): String? = intent?.getStringExtra("pairInvite")
}
