// Generated from design/tokens.json by tools/tokens/tokens.py. Do not edit.
package app.rove.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

@Immutable
data class RoveColours(
    val surfaceBase: Color,
    val surfaceSidebar: Color,
    val surfaceRaised: Color,
    val surfaceHover: Color,
    val surfacePressed: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textError: Color,
    val outlineSubtle: Color,
    val outlineStrong: Color,
)

@Immutable
data class RoveAccentColours(
    val accent: Color,
    val accentHover: Color,
    val accentPressed: Color,
    val onAccent: Color,
    val accentSurface: Color,
)

val LightColours = RoveColours(
    surfaceBase = Color(0xFFFFFFFF),
    surfaceSidebar = Color(0xFFF4F5F6),
    surfaceRaised = Color(0xFFECEEEF),
    surfaceHover = Color(0xFFE5E8E9),
    surfacePressed = Color(0xFFDADEE0),
    textPrimary = Color(0xFF111416),
    textSecondary = Color(0xFF4E565C),
    textError = Color(0xFFA4161A),
    outlineSubtle = Color(0xFFDADEE0),
    outlineStrong = Color(0xFF6A7278),
)

val DarkColours = RoveColours(
    surfaceBase = Color(0xFF0E1011),
    surfaceSidebar = Color(0xFF151819),
    surfaceRaised = Color(0xFF1D2022),
    surfaceHover = Color(0xFF25292B),
    surfacePressed = Color(0xFF2F3437),
    textPrimary = Color(0xFFF2F4F5),
    textSecondary = Color(0xFFA9B1B6),
    textError = Color(0xFFFF9A94),
    outlineSubtle = Color(0xFF2F3437),
    outlineStrong = Color(0xFF868F95),
)

enum class RoveAccent(val light: RoveAccentColours, val dark: RoveAccentColours) {
    Ember(
        light = RoveAccentColours(
            accent = Color(0xFFAD3502),
            accentHover = Color(0xFF962D01),
            accentPressed = Color(0xFF852600),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFFEE1D7),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFFF48B6A),
            accentHover = Color(0xFFFE9F81),
            accentPressed = Color(0xFFDF7858),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF3F231B),
        ),
    ),
    Amber(
        light = RoveAccentColours(
            accent = Color(0xFF825600),
            accentHover = Color(0xFF704A02),
            accentPressed = Color(0xFF624001),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFF6E5CF),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFFCF9F5A),
            accentHover = Color(0xFFDFAE69),
            accentPressed = Color(0xFFBB8C47),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF382810),
        ),
    ),
    Moss(
        light = RoveAccentColours(
            accent = Color(0xFF2E6C28),
            accentHover = Color(0xFF1E5D19),
            accentPressed = Color(0xFF10520A),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFDBEED9),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFF82B47C),
            accentHover = Color(0xFF91C48B),
            accentPressed = Color(0xFF70A16A),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF1E311C),
        ),
    ),
    Tide(
        light = RoveAccentColours(
            accent = Color(0xFF026783),
            accentHover = Color(0xFF035870),
            accentPressed = Color(0xFF004C62),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFD0EDFA),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFF63B1CF),
            accentHover = Color(0xFF73C1DF),
            accentPressed = Color(0xFF509EBB),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF0D303C),
        ),
    ),
    Iris(
        light = RoveAccentColours(
            accent = Color(0xFF5D4FB9),
            accentHover = Color(0xFF5040A8),
            accentPressed = Color(0xFF46349B),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFE5E5FE),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFFA29DF7),
            accentHover = Color(0xFFB2AFFE),
            accentPressed = Color(0xFF8F8BE2),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF292841),
        ),
    ),
    Rose(
        light = RoveAccentColours(
            accent = Color(0xFFB22358),
            accentHover = Color(0xFFA1084A),
            accentPressed = Color(0xFF8F0040),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFFEDFE5),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFFF783A0),
            accentHover = Color(0xFFFE9AB2),
            accentPressed = Color(0xFFE2708E),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF3E2128),
        ),
    ),
    Ink(
        light = RoveAccentColours(
            accent = Color(0xFF222222),
            accentHover = Color(0xFF161616),
            accentPressed = Color(0xFF0D0D0D),
            onAccent = Color(0xFFFFFFFF),
            accentSurface = Color(0xFFE8E8E8),
        ),
        dark = RoveAccentColours(
            accent = Color(0xFFE8E8E8),
            accentHover = Color(0xFFF8F8F8),
            accentPressed = Color(0xFFD4D4D4),
            onAccent = Color(0xFF0E1011),
            accentSurface = Color(0xFF2B2B2B),
        ),
    ),
    ;

    companion object {
        val Default = Ember
    }
}

object RoveType {
    val Display = TextStyle(
        fontSize = 40.sp,
        lineHeight = 44.sp,
        fontWeight = FontWeight(800),
        letterSpacing = (-0.025).em,
    )
    val Title = TextStyle(
        fontSize = 24.sp,
        lineHeight = 30.sp,
        fontWeight = FontWeight(700),
        letterSpacing = (-0.015).em,
    )
    val Heading = TextStyle(
        fontSize = 18.sp,
        lineHeight = 24.sp,
        fontWeight = FontWeight(600),
        letterSpacing = (0).em,
    )
    val Body = TextStyle(
        fontSize = 16.sp,
        lineHeight = 24.sp,
        fontWeight = FontWeight(400),
        letterSpacing = (0).em,
    )
    val Label = TextStyle(
        fontSize = 15.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight(500),
        letterSpacing = (0).em,
    )
    val LabelStrong = TextStyle(
        fontSize = 15.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight(700),
        letterSpacing = (0).em,
    )
    val Caption = TextStyle(
        fontSize = 13.sp,
        lineHeight = 18.sp,
        fontWeight = FontWeight(500),
        letterSpacing = (0.01).em,
    )
}

object RoveSpacing {
    val Hairline = 1.dp
    val Xxs = 2.dp
    val Xs = 4.dp
    val Sm = 8.dp
    val Md = 12.dp
    val Lg = 16.dp
    val Xl = 24.dp
    val Xxl = 32.dp
    val Xxxl = 48.dp
    val Page = 40.dp
}

object RoveRadius {
    val Control = 6.dp
    val Artwork = 4.dp
    val Panel = 10.dp
    val Full = 999.dp
}

object RoveIcon {
    val Sm = 16.dp
    val Md = 20.dp
    val Lg = 24.dp
    val Hero = 56.dp
}

object RoveSize {
    val Control = 36.dp
    val TouchTarget = 48.dp
    val NavItem = 32.dp
    val Sidebar = 232.dp
    val Rail = 64.dp
    val PlayerArtwork = 56.dp
    val PlayButton = 44.dp
    val Tile = 168.dp
    val Reading = 520.dp
    val ArtworkHero = 200.dp
    val FocusRing = 2.dp
}

/** Durations in milliseconds. */
object RoveMotion {
    const val Quick = 120
    const val Gentle = 200
}
