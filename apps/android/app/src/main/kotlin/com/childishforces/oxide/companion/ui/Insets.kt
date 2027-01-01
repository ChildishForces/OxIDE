// Where the system's bars are, hidden or not: what's under the gallery stays
// put while they're away.

package com.childishforces.oxide.companion.ui

import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBarsIgnoringVisibility
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.systemBarsIgnoringVisibility
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable

object Insets {
    private val all: WindowInsets
        @OptIn(ExperimentalLayoutApi::class) @Composable
        get() = WindowInsets.systemBarsIgnoringVisibility.union(WindowInsets.displayCutout)

    val sides: WindowInsets @Composable get() = all.only(WindowInsetsSides.Horizontal)

    /** A screen's own bar. */
    val top: WindowInsets @Composable get() = all.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top)

    /** Above the keyboard, or what the system keeps at the bottom. */
    val bottom: WindowInsets
        @OptIn(ExperimentalLayoutApi::class) @Composable
        get() = WindowInsets.ime.union(WindowInsets.navigationBarsIgnoringVisibility)
}
