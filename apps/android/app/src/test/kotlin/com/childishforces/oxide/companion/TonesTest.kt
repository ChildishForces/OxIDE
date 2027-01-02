package com.childishforces.oxide.companion

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import com.childishforces.oxide.companion.ui.harmonized
import com.childishforces.oxide.companion.ui.hue
import com.childishforces.oxide.companion.ui.toned
import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TonesTest {
    private val red = Color(0xFFDB5C5C)
    private val green = Color(0xFF57965C)
    private val palettes = listOf(0xFF1A73E8, 0xFFB5651D, 0xFF2E7D32, 0xFF8E24AA, 0xFFD81B60).map { Color(it) }

    private fun apart(a: Color, b: Color) = abs((a.hue() - b.hue() + 540) % 360 - 180)

    private fun lightness(c: Color) = c.convert(ColorSpaces.Oklab).red

    /** In any palette, a red stays a red and a green a green. */
    @Test
    fun harmonizingTurnsAHueTowardThePaletteByFifteenDegreesAtMost() {
        for (palette in palettes) for (color in listOf(red, green)) {
            val to = color.harmonized(palette)
            assertTrue(apart(to, color) <= 15.5f)
            assertTrue(apart(to, palette) <= apart(color, palette) + 0.5f)
            assertEquals(lightness(color), lightness(to), 0.02f)
        }
    }

    /** The short way round, over 0°. */
    @Test
    fun harmonizingCrossesZero() {
        val pink = Color(0xFFD81B60)
        val orange = Color(0xFFB5651D)
        assertTrue(apart(pink.harmonized(orange), orange) < apart(pink, orange))
        assertTrue(apart(orange.harmonized(pink), pink) < apart(orange, pink))
    }

    @Test
    fun aColorHarmonizedWithItselfIsUnchanged() {
        val same = red.harmonized(red)
        assertEquals(red.red, same.red, 0.01f)
        assertEquals(red.green, same.green, 0.01f)
        assertEquals(red.blue, same.blue, 0.01f)
    }

    @Test
    fun tonedSetsTheLightnessAndKeepsTheHue() {
        for (l in listOf(0.3f, 0.9f)) {
            val to = green.toned(l, 0.05f)
            assertEquals(l, lightness(to), 0.02f)
            assertTrue(apart(to, green) < 4f)
        }
    }
}
