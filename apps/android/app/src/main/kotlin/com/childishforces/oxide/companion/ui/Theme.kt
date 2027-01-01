// Material 3 in the wallpaper's colors (the maintainer's choice,
// D-1798837226): every surface, button and text comes from the phone's palette.
// What has a meaning of its own (a diff, "needs input", a project's color)
// starts from the desktop theme's color and is harmonized with the palette.
// The font is the desktop's, Inter, in Material's expressive type scale.

package com.childishforces.oxide.companion.ui

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Typography
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.model.projectColor

/** The palette by what the app uses it for, and the colors with a meaning. */
@Immutable
class OxideColors(context: Context, val scheme: ColorScheme, dark: Boolean) {
    /** What's read: the chat, a file. */
    val background = scheme.surface

    /** Behind groups of rows. */
    val shell = scheme.surfaceContainer
    val row = scheme.surfaceBright
    val chosen = scheme.secondaryContainer
    val card = scheme.surfaceContainerHigh
    val popup = scheme.surfaceContainerHigh
    val codeBlock = scheme.surfaceContainer
    val fill = scheme.surfaceContainerHighest
    val line = scheme.outlineVariant
    val text = scheme.onSurface
    val textSecondary = scheme.onSurfaceVariant
    val accent = scheme.primary
    val error = scheme.error

    private val of = { id: Int -> Color(context.getColor(id)).harmonized(scheme.primary) }
    val success = of(R.color.oxide_success)
    val warning = of(R.color.oxide_warning)
    val attention = of(R.color.oxide_attention)
    val added = of(R.color.oxide_added)
    val removed = of(R.color.oxide_removed)
    val diffAdded = added.toned(if (dark) 0.34f else 0.93f, 0.06f)
    val diffAddedText = added.toned(if (dark) 0.9f else 0.36f, 0.1f)
    val diffRemoved = removed.toned(if (dark) 0.34f else 0.93f, 0.06f)
    val diffRemovedText = removed.toned(if (dark) 0.9f else 0.36f, 0.12f)
    private val projects = listOf(
        R.color.oxide_project_icon_1, R.color.oxide_project_icon_2, R.color.oxide_project_icon_3,
        R.color.oxide_project_icon_4, R.color.oxide_project_icon_5, R.color.oxide_project_icon_6,
    ).map(of)

    /** A project's color, as what its initials are on, and the initials'. */
    private val tiles = projects.map {
        it.toned(if (dark) 0.42f else 0.88f, 0.09f) to it.toned(if (dark) 0.93f else 0.34f, 0.1f)
    }

    fun project(name: String): Pair<Color, Color> = tiles[projectColor(name) - 1]
}

private val LocalOxide = staticCompositionLocalOf<OxideColors> { error("outside CompanionTheme") }

private val Inter = FontFamily(
    Font(R.font.inter_regular, FontWeight.Normal),
    Font(R.font.inter_medium, FontWeight.Medium),
    // The desktop's bold is 600; Inter ships 700 as its nearest.
    Font(R.font.inter_bold, FontWeight.Bold),
)

/** Material's scale in Inter, whose big sizes are set tighter than Roboto's. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
private val typography = Typography().run {
    fun TextStyle.inter() = copy(fontFamily = Inter)
    fun TextStyle.big() =
        copy(fontFamily = Inter, fontWeight = FontWeight.Bold, letterSpacing = (-0.02).em)
    copy(
        displayLarge = displayLarge.big(), displayMedium = displayMedium.big(), displaySmall = displaySmall.big(),
        headlineLarge = headlineLarge.big(), headlineMedium = headlineMedium.big(),
        headlineSmall = headlineSmall.big(), titleLarge = titleLarge.big(),
        titleMedium = titleMedium.inter(), titleSmall = titleSmall.inter(), bodyLarge = bodyLarge.inter(),
        bodyMedium = bodyMedium.inter(), bodySmall = bodySmall.inter(), labelLarge = labelLarge.inter(),
        labelMedium = labelMedium.inter(), labelSmall = labelSmall.inter(),
        displayLargeEmphasized = displayLarge.big(), displayMediumEmphasized = displayMedium.big(),
        displaySmallEmphasized = displaySmall.big(), headlineLargeEmphasized = headlineLarge.big(),
        headlineMediumEmphasized = headlineMedium.big(), headlineSmallEmphasized = headlineSmall.big(),
        titleLargeEmphasized = titleLarge.big(), titleMediumEmphasized = titleMediumEmphasized.inter(),
        titleSmallEmphasized = titleSmallEmphasized.inter(), bodyLargeEmphasized = bodyLargeEmphasized.inter(),
        bodyMediumEmphasized = bodyMediumEmphasized.inter(), bodySmallEmphasized = bodySmallEmphasized.inter(),
        labelLargeEmphasized = labelLargeEmphasized.inter(), labelMediumEmphasized = labelMediumEmphasized.inter(),
        labelSmallEmphasized = labelSmallEmphasized.inter())
}

/** The scale by what the app uses it for. */
object Oxide {
    val colors: OxideColors
        @Composable @ReadOnlyComposable get() = LocalOxide.current

    private fun TextStyle.at(weight: FontWeight, spacing: TextUnit = 0.sp) =
        copy(fontWeight = weight, letterSpacing = spacing)

    val display = typography.headlineLarge
    val title = typography.headlineMedium
    val heading = typography.titleLarge.copy(fontSize = 20.sp, lineHeight = 26.sp)
    val body = typography.bodyLarge.at(FontWeight.Normal)
    val bodyMedium = typography.bodyLarge.at(FontWeight.Medium)
    val bodyBold = typography.bodyLarge.at(FontWeight.Bold)
    val small = typography.bodyMedium.at(FontWeight.Normal)
    val smallMedium = typography.bodyMedium.at(FontWeight.Medium)
    val smallBold = typography.bodyMedium.at(FontWeight.Bold)
    val caption = typography.bodySmall.at(FontWeight.Normal)
    val captionMedium = typography.bodySmall.at(FontWeight.Medium)

    /** Code: the phone's monospaced font, as the desktop's isn't bundled. */
    fun mono(size: Float = 13.5f) =
        TextStyle(fontFamily = FontFamily.Monospace, fontSize = size.sp, lineHeight = (size * 1.4f).sp)
}

object OxideShape {
    val card = RoundedCornerShape(28.dp)

    /** A box in a card, and a block of its own in the transcript. */
    val box = RoundedCornerShape(16.dp)
    val block = RoundedCornerShape(16.dp)
    val picture = RoundedCornerShape(20.dp)
    val menu = RoundedCornerShape(20.dp)

    /** Yours, its corner toward you. */
    val bubble = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp, bottomEnd = 6.dp, bottomStart = 24.dp)
}

/**
 * The most the chat's rows and the list take of a wide screen: longer lines
 * are hard to read.
 */
val COLUMN = 752.dp

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun CompanionTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val context = LocalContext.current
    // Every Android it runs on has a palette; a new wallpaper's recreates the
    // activity.
    val scheme = if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
    // The resources are the theme's own by the configuration.
    val c = remember(context, dark, scheme.primary, scheme.surface) {
        OxideColors(context.forNight(dark), scheme, dark)
    }
    CompositionLocalProvider(LocalOxide provides c) {
        MaterialExpressiveTheme(c.scheme, MotionScheme.expressive(), typography = typography) {
            CompositionLocalProvider(LocalContentColor provides c.text, LocalTextStyle provides Oxide.body, content = content)
        }
    }
}

private fun Context.forNight(dark: Boolean): Context {
    val night = android.content.res.Configuration.UI_MODE_NIGHT_MASK
    val config = android.content.res.Configuration(resources.configuration)
    val mode = if (dark) android.content.res.Configuration.UI_MODE_NIGHT_YES
    else android.content.res.Configuration.UI_MODE_NIGHT_NO
    config.uiMode = (config.uiMode and night.inv()) or mode
    return createConfigurationContext(config)
}

/** One of Material's symbols, in the text's color. */
@Composable
fun Sign(
    @DrawableRes id: Int, size: Dp = 24.dp, modifier: Modifier = Modifier, label: String? = null,
    tint: Color = LocalContentColor.current,
) {
    Icon(painterResource(id), contentDescription = label, modifier.size(size), tint = tint)
}
