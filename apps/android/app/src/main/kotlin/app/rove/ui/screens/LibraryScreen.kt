package app.rove.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import app.rove.R
import app.rove.ui.Section
import app.rove.ui.components.BodyText
import app.rove.ui.components.Page
import app.rove.ui.theme.RoveIcon
import app.rove.ui.theme.RoveRadius
import app.rove.ui.theme.RoveSize
import app.rove.ui.theme.RoveSpacing
import app.rove.ui.theme.RoveTheme
import app.rove.ui.theme.RoveType

/** Every section that shows music, while the library is empty: a blank sleeve, and what belongs here. */
@Composable
fun LibraryScreen(section: Section, modifier: Modifier = Modifier) {
    val empty = section.empty ?: return
    Page(modifier) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .size(RoveSize.ArtworkHero)
                .background(RoveTheme.colours.surfaceRaised, RoundedCornerShape(RoveRadius.Artwork)),
        ) {
            Icon(
                painter = painterResource(section.icon),
                contentDescription = null,
                tint = RoveTheme.colours.outlineStrong,
                modifier = Modifier.size(RoveIcon.Hero),
            )
        }
        Column(verticalArrangement = Arrangement.spacedBy(RoveSpacing.Sm)) {
            Text(
                text = stringResource(empty.title),
                style = RoveType.Title,
                color = RoveTheme.colours.textPrimary,
            )
            BodyText(stringResource(empty.body), Modifier.widthIn(max = RoveSize.Reading))
            BodyText(stringResource(R.string.empty_note), Modifier.widthIn(max = RoveSize.Reading))
        }
    }
}
