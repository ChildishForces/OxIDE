// The colors with a meaning of their own (a diff's, "needs input") beside the
// wallpaper's: their hue moves a little toward the palette's, as Material's
// harmonized colors do, and their lightness is set by where they're used.
// Worked out in Oklab, where equal steps look equal.

package com.childishforces.oxide.companion.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sign
import kotlin.math.sin

/** Material's most, in degrees: a red stays a red. */
private const val MOST = 15f

private fun Color.lab(): Triple<Float, Float, Float> {
    val lab = convert(ColorSpaces.Oklab)
    return Triple(lab.red, lab.green, lab.blue)
}

/** In degrees, 0 to 360. */
internal fun Color.hue(): Float {
    val (_, a, b) = lab()
    return ((atan2(b, a) * 180 / PI).toFloat() + 360) % 360
}

private fun of(lightness: Float, chroma: Float, hue: Float): Color {
    val at = hue * PI / 180
    val lab = Color(lightness, chroma * cos(at).toFloat(), chroma * sin(at).toFloat(), 1f, ColorSpaces.Oklab)
    return lab.convert(ColorSpaces.Srgb)
}

/** This color with its hue turned toward [other]'s: half the way, 15° at most. */
internal fun Color.harmonized(other: Color): Color {
    val (l, a, b) = lab()
    val turn = ((other.hue() - hue() + 540) % 360) - 180
    return of(l, hypot(a, b), hue() + sign(turn) * minOf(abs(turn) / 2, MOST))
}

/** This color's hue at a [lightness] (0 to 1), no stronger than [chroma]. */
internal fun Color.toned(lightness: Float, chroma: Float): Color {
    val (_, a, b) = lab()
    return of(lightness, minOf(hypot(a, b), chroma), hue())
}
