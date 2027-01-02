package com.childishforces.oxide.companion.support

import android.content.Intent

/** What only a development build does (`src/debug`): in a release, nothing. */
object Development {
    const val ON = false

    fun invite(intent: Intent?): String? = null
}
