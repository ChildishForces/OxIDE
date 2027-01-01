// The app's one window. It asks for the owner's fingerprint or face once a
// launch (D-1797295529), and connects while it's in front.

package com.childishforces.oxide.companion

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.security.AppLock
import com.childishforces.oxide.companion.security.Presence
import com.childishforces.oxide.companion.support.Development
import com.childishforces.oxide.companion.support.LocalNetwork
import com.childishforces.oxide.companion.ui.CompanionTheme
import com.childishforces.oxide.companion.ui.Root
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val companion get() = application as CompanionApp
    private val permission = registerForActivityResult(RequestPermission()) { LocalNetwork.answered() }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // The list of recent apps shows a blank card, not the sessions.
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(false)
        Presence.install(this)
        LocalNetwork.attach(permission::launch)
        val (app, lock, nav) = companion.let { Triple(it.app, it.lock, it.nav) }
        setContent { CompanionTheme { Root(app, lock, nav) } }
        // The launch screen stays until the app knows what to show, or for a
        // second.
        val content = findViewById<View>(android.R.id.content)
        val since = System.currentTimeMillis()
        content.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (!app.ready && System.currentTimeMillis() - since < 1000) return false
                content.viewTreeObserver.removeOnPreDrawListener(this)
                return true
            }
        })
        companion.buzz = { level ->
            when (level) {
                Toast.Level.Error -> content.performHapticFeedback(HapticFeedbackConstants.REJECT)
                Toast.Level.Attention -> content.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
                Toast.Level.Done, Toast.Level.Info -> {}
            }
        }
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                try {
                    snapshotFlow { app.ready to lock.state }.collect { (ready, state) ->
                        if (!ready) return@collect
                        // Asked for as the app launches; after that, when the
                        // user taps Unlock.
                        if (state == AppLock.State.Locked) lock.unlock(this@MainActivity)
                        if (state == AppLock.State.Unlocked) {
                            app.toaster.shows(true)
                            if (app.macs.isNotEmpty()) LocalNetwork.ask()
                            app.activate()
                            invited(intent)
                        }
                    }
                } finally {
                    app.toaster.shows(false)
                    if (!isChangingConfigurations) app.deactivate()
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (companion.lock.state == AppLock.State.Unlocked) invited(intent)
    }

    /** A development build pairs with an invite it's started with. */
    private fun invited(intent: Intent?) {
        val invite = Development.invite(intent) ?: return
        intent?.removeExtra("pairInvite")
        if (companion.app.macs.isEmpty()) companion.nav.firstPairing.begin(invite)
    }

    override fun onResume() {
        super.onResume()
        // Before Android 13 a flag keeps the window out of the recent apps.
        if (Build.VERSION.SDK_INT < 33) window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    override fun onPause() {
        if (Build.VERSION.SDK_INT < 33) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        super.onPause()
    }

    override fun onDestroy() {
        LocalNetwork.attach(null)
        companion.buzz = {}
        // Closed, not only turned: the next launch asks again.
        if (isFinishing) companion.lock.lock()
        super.onDestroy()
    }
}
