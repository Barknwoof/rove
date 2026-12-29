package app.rove.ui.theme

import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.LocalActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb

enum class ThemeChoice { System, Light, Dark }

private val LocalColours = staticCompositionLocalOf { LightColours }
private val LocalAccent = staticCompositionLocalOf { RoveAccent.Default.light }

/** The token colours of the current theme. */
object RoveTheme {
    val colours: RoveColours
        @Composable get() = LocalColours.current
    val accent: RoveAccentColours
        @Composable get() = LocalAccent.current
}

@Composable
fun RoveTheme(theme: ThemeChoice, accent: RoveAccent, content: @Composable () -> Unit) {
    val dark = when (theme) {
        ThemeChoice.System -> isSystemInDarkTheme()
        ThemeChoice.Light -> false
        ThemeChoice.Dark -> true
    }
    val colours = if (dark) DarkColours else LightColours
    val accentColours = if (dark) accent.dark else accent.light

    SystemBars(dark)
    CompositionLocalProvider(LocalColours provides colours, LocalAccent provides accentColours) {
        MaterialTheme(
            colorScheme = materialColours(dark, colours, accentColours),
            typography = MaterialTypography,
            content = content,
        )
    }
}

/** Dark or light bar icons that match the theme chosen in the app, not only the one of the system. */
@Composable
private fun SystemBars(dark: Boolean) {
    val activity = LocalActivity.current as? ComponentActivity ?: return
    LaunchedEffect(activity, dark) {
        val transparent = Color.Transparent.toArgb()
        val style = SystemBarStyle.auto(transparent, transparent) { dark }
        activity.enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
    }
}

/** Gives the Material components the token colours, so that none of the Material defaults shows. */
private fun materialColours(dark: Boolean, colours: RoveColours, accent: RoveAccentColours) =
    (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = accent.accent,
        onPrimary = accent.onAccent,
        primaryContainer = accent.accentSurface,
        onPrimaryContainer = colours.textPrimary,
        secondary = accent.accent,
        onSecondary = accent.onAccent,
        secondaryContainer = accent.accentSurface,
        onSecondaryContainer = colours.textPrimary,
        background = colours.surfaceBase,
        onBackground = colours.textPrimary,
        surface = colours.surfaceBase,
        onSurface = colours.textPrimary,
        surfaceVariant = colours.surfaceRaised,
        onSurfaceVariant = colours.textSecondary,
        surfaceTint = Color.Transparent,
        surfaceContainerLow = colours.surfaceSidebar,
        surfaceContainer = colours.surfaceSidebar,
        surfaceContainerHigh = colours.surfaceRaised,
        surfaceContainerHighest = colours.surfaceRaised,
        outline = colours.outlineStrong,
        outlineVariant = colours.outlineSubtle,
        error = colours.textError,
    )

private val MaterialTypography = Typography(
    displaySmall = RoveType.Display,
    headlineSmall = RoveType.Title,
    titleMedium = RoveType.Heading,
    bodyLarge = RoveType.Body,
    bodyMedium = RoveType.Body,
    labelLarge = RoveType.Label,
    labelMedium = RoveType.Caption,
)
