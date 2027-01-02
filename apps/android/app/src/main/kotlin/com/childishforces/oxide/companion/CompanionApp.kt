// OxIDE Companion for Android: answer OxIDE's agent sessions from a phone or
// a tablet (ADR 0026). The iOS app (`apps/ios`) does the same with the same
// Rust core; what the two show and when is kept in step.

package com.childishforces.oxide.companion

import android.app.Application
import android.content.Context
import android.os.SystemClock
import android.view.accessibility.AccessibilityManager
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.ComposerMedia
import com.childishforces.oxide.companion.model.Navigator
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.model.Toaster
import com.childishforces.oxide.companion.security.AppLock
import com.childishforces.oxide.companion.security.Storage
import com.childishforces.oxide.companion.support.Device
import com.childishforces.oxide.companion.support.LocalNetwork
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch

/**
 * What outlives the activity: the connection, where the app is, and that it's
 * been unlocked.
 */
class CompanionApp : Application() {
    val scope = MainScope()
    val lock = AppLock()
    lateinit var app: AppModel
        private set
    lateinit var nav: Navigator
        private set

    /** Buzzes for a toast that matters: the activity's view does it. */
    var buzz: (Toast.Level) -> Unit = {}

    override fun onCreate() {
        super.onCreate()
        Device.install(this)
        Storage.install(this)
        LocalNetwork.install(this)
        ComposerMedia.install(this)
        val reader = getSystemService(Context.ACCESSIBILITY_SERVICE) as AccessibilityManager
        app = AppModel(
            this, scope,
            Toaster(
                scope, SystemClock::elapsedRealtime, said = { buzz(it.level) },
                readAloud = { reader.isTouchExplorationEnabled }))
        nav = Navigator(app, scope)
        // Before anything is shown or any connection made, a marked
        // revocation's erasure is finished and old caches expire
        // (D-1797200935).
        scope.launch { app.start() }
    }
}
