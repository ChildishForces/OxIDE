// OxIDE desktop's look on Android: its theme's colors, its UI font (Inter)
// and its icons, on Material 3's roles, shapes, components and motion (the
// maintainer's choice). All three come from the desktop's own files: `cargo
// xtask android-core` writes them as resources in `Generated/res`.

package com.childishforces.oxide.companion.ui

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.unit.sp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.model.projectColor

/** The desktop theme's colors, by the names `xtask/src/ios.rs` gives its keys. */
@Immutable
class OxideColors(context: Context) {
    private val of = { id: Int -> Color(context.getColor(id)) }
    val background = of(R.color.oxide_background)
    val shell = of(R.color.oxide_shell)
    val card = of(R.color.oxide_card)
    val popup = of(R.color.oxide_popup)
    val popupBorder = of(R.color.oxide_popup_border)
    val codeBlock = of(R.color.oxide_code_block)
    val fill = of(R.color.oxide_fill)
    val fillStrong = of(R.color.oxide_fill_strong)
    val fillSubtle = of(R.color.oxide_fill_subtle)
    val line = of(R.color.oxide_line)
    val tableHeader = of(R.color.oxide_table_header)
    val border = of(R.color.oxide_border)
    val borderStrong = of(R.color.oxide_border_strong)
    val text = of(R.color.oxide_text)
    val textLabel = of(R.color.oxide_text_label)
    val textSecondary = of(R.color.oxide_text_secondary)
    val textMuted = of(R.color.oxide_text_muted)
    val textSubtle = of(R.color.oxide_text_subtle)
    val textGrey = of(R.color.oxide_text_grey)
    val accent = of(R.color.oxide_accent)
    val checked = of(R.color.oxide_checked)
    val error = of(R.color.oxide_error)
    val success = of(R.color.oxide_success)
    val warning = of(R.color.oxide_warning)
    val attention = of(R.color.oxide_attention)
    val link = of(R.color.oxide_link)
    val shimmerGlow = of(R.color.oxide_shimmer_glow)
    val prose = of(R.color.oxide_prose)
    val code = of(R.color.oxide_code)
    val added = of(R.color.oxide_added)
    val removed = of(R.color.oxide_removed)
    val diffAdded = of(R.color.oxide_diff_added)
    val diffAddedText = of(R.color.oxide_diff_added_text)
    val diffRemoved = of(R.color.oxide_diff_removed)
    val diffRemovedText = of(R.color.oxide_diff_removed_text)
    val buttonText = of(R.color.oxide_button_text)
    val buttonDefault = of(R.color.oxide_button_default)
    val buttonDefaultText = of(R.color.oxide_button_default_text)
    private val projects = listOf(
        R.color.oxide_project_icon_1, R.color.oxide_project_icon_2, R.color.oxide_project_icon_3,
        R.color.oxide_project_icon_4, R.color.oxide_project_icon_5, R.color.oxide_project_icon_6,
    ).map(of)

    fun project(name: String): Color = projects[projectColor(name) - 1]
}

private val LocalOxide = staticCompositionLocalOf<OxideColors> { error("outside CompanionTheme") }

private val Inter = FontFamily(
    Font(R.font.inter_regular, FontWeight.Normal),
    Font(R.font.inter_medium, FontWeight.Medium),
    // The desktop's bold is 600; Inter ships 700 as its nearest.
    Font(R.font.inter_bold, FontWeight.Bold),
)

object Oxide {
    val colors: OxideColors
        @Composable @ReadOnlyComposable get() = LocalOxide.current

    private fun font(size: TextUnit, line: TextUnit, weight: FontWeight = FontWeight.Normal) =
        TextStyle(fontFamily = Inter, fontWeight = weight, fontSize = size, lineHeight = line)

    /**
     * The phone's sizes are the desktop's scaled up for reading at arm's
     * length: its 13 px text is 16 sp here, its 12 px rows 14 sp.
     */
    val title = font(22.sp, 28.sp, FontWeight.Bold)
    val heading = font(17.sp, 24.sp, FontWeight.Bold)
    val body = font(16.sp, 23.sp)
    val bodyMedium = font(16.sp, 23.sp, FontWeight.Medium)
    val bodyBold = font(16.sp, 23.sp, FontWeight.Bold)
    val small = font(14.sp, 20.sp)
    val smallMedium = font(14.sp, 20.sp, FontWeight.Medium)
    val smallBold = font(14.sp, 20.sp, FontWeight.Bold)
    val caption = font(12.5.sp, 17.sp)
    val captionMedium = font(12.5.sp, 17.sp, FontWeight.Medium)

    /** Code: the phone's monospaced font, as the desktop's isn't bundled. */
    fun mono(size: Float = 13.5f) =
        TextStyle(fontFamily = FontFamily.Monospace, fontSize = size.sp, lineHeight = (size * 1.4f).sp)
}

object OxideShape {
    /** A card, and a group of rows at its ends. */
    val card = RoundedCornerShape(24.dp)

    /** A box in a card: concentric with it. */
    val box = RoundedCornerShape(14.dp)

    /** A block of its own in the transcript: code, a diff, a table. */
    val block = RoundedCornerShape(14.dp)
    val picture = RoundedCornerShape(20.dp)
    val menu = RoundedCornerShape(16.dp)

    /** Yours, its corner toward you. */
    val bubble = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp, bottomEnd = 6.dp, bottomStart = 20.dp)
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
    // The resources are the theme's own by the configuration.
    val c = remember(context, dark) { OxideColors(context.forNight(dark)) }
    val scheme = remember(c) {
        (if (dark) darkColorScheme() else lightColorScheme()).copy(
            primary = c.buttonDefault, onPrimary = c.buttonDefaultText,
            primaryContainer = c.buttonDefault, onPrimaryContainer = c.buttonDefaultText,
            inversePrimary = c.link,
            secondary = c.accent, onSecondary = c.buttonDefaultText,
            secondaryContainer = c.fillStrong, onSecondaryContainer = c.buttonText,
            tertiary = c.success, onTertiary = c.background,
            tertiaryContainer = c.fill, onTertiaryContainer = c.text,
            background = c.background, onBackground = c.text,
            surface = c.background, onSurface = c.text,
            surfaceVariant = c.fill, onSurfaceVariant = c.textSecondary,
            surfaceTint = Color.Transparent,
            surfaceDim = c.shell, surfaceBright = c.background,
            surfaceContainerLowest = c.background, surfaceContainerLow = c.card,
            surfaceContainer = c.popup, surfaceContainerHigh = c.popup, surfaceContainerHighest = c.fill,
            inverseSurface = c.text, inverseOnSurface = c.background,
            error = c.error, onError = c.background, errorContainer = c.fill, onErrorContainer = c.error,
            outline = c.border, outlineVariant = c.line)
    }
    androidx.compose.runtime.CompositionLocalProvider(LocalOxide provides c) {
        MaterialExpressiveTheme(
            colorScheme = scheme, motionScheme = MotionScheme.expressive(), typography = typography) {
            androidx.compose.runtime.CompositionLocalProvider(
                LocalContentColor provides c.text,
                androidx.compose.material3.LocalTextStyle provides Oxide.body, content = content)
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

private val typography = Typography().run {
    fun TextStyle.inter() = copy(fontFamily = Inter)
    copy(
        displayLarge = displayLarge.inter(), displayMedium = displayMedium.inter(),
        displaySmall = displaySmall.inter(), headlineLarge = headlineLarge.inter(),
        headlineMedium = headlineMedium.inter(), headlineSmall = headlineSmall.inter(),
        titleLarge = Oxide.title, titleMedium = Oxide.bodyBold, titleSmall = Oxide.smallBold,
        bodyLarge = Oxide.body, bodyMedium = Oxide.small, bodySmall = Oxide.caption,
        labelLarge = Oxide.smallMedium, labelMedium = Oxide.captionMedium, labelSmall = labelSmall.inter())
}

/** An icon from the desktop at a size, in its own colors. */
@Composable
fun OxideIcon(@DrawableRes id: Int, size: Dp = 16.dp, modifier: Modifier = Modifier) {
    Image(painterResource(id), contentDescription = null, modifier.size(size))
}

/** One of Android's signs, in the text's color. */
@Composable
fun Sign(
    @DrawableRes id: Int, size: Dp = 24.dp, modifier: Modifier = Modifier, label: String? = null,
    tint: Color = LocalContentColor.current,
) {
    Icon(painterResource(id), contentDescription = label, modifier.size(size), tint = tint)
}
