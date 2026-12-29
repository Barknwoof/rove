package app.rove.ui.screens

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.rove.R
import app.rove.ui.components.BodyText
import app.rove.ui.components.Page
import app.rove.ui.components.PageGroup
import app.rove.ui.theme.DarkColours
import app.rove.ui.theme.RoveAccent
import app.rove.ui.theme.RoveIcon
import app.rove.ui.theme.RoveSize
import app.rove.ui.theme.RoveSpacing
import app.rove.ui.theme.RoveTheme
import app.rove.ui.theme.RoveType
import app.rove.ui.theme.ThemeChoice

@Composable
fun SettingsScreen(
    theme: ThemeChoice,
    onTheme: (ThemeChoice) -> Unit,
    accent: RoveAccent,
    onAccent: (RoveAccent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val dark = RoveTheme.colours == DarkColours
    Page(modifier) {
        PageGroup(stringResource(R.string.settings_theme)) {
            Column(Modifier.selectableGroup()) {
                ThemeChoice.entries.forEach { choice ->
                    ChoiceRow(stringResource(choice.label), choice == theme, onClick = { onTheme(choice) })
                }
            }
        }
        PageGroup(stringResource(R.string.settings_accent)) {
            Column(Modifier.selectableGroup()) {
                RoveAccent.entries.forEach { choice ->
                    ChoiceRow(
                        label = stringResource(choice.label),
                        selected = choice == accent,
                        onClick = { onAccent(choice) },
                        swatch = (if (dark) choice.dark else choice.light).accent,
                    )
                }
            }
        }
        BodyText(stringResource(R.string.settings_not_saved))
    }
}

@Composable
private fun ChoiceRow(label: String, selected: Boolean, onClick: () -> Unit, swatch: Color? = null) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(RoveSpacing.Md),
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = RoveSize.TouchTarget)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick),
    ) {
        // The row handles the click, so that the whole row is one item for a screen reader.
        RadioButton(selected = selected, onClick = null)
        if (swatch != null) {
            Box(
                Modifier
                    .size(RoveIcon.Md)
                    .background(swatch, CircleShape),
            )
        }
        Text(text = label, style = RoveType.Label, color = RoveTheme.colours.textPrimary)
    }
}

@get:StringRes
private val ThemeChoice.label: Int
    get() = when (this) {
        ThemeChoice.System -> R.string.theme_system
        ThemeChoice.Light -> R.string.theme_light
        ThemeChoice.Dark -> R.string.theme_dark
    }

@get:StringRes
private val RoveAccent.label: Int
    get() = when (this) {
        RoveAccent.Ember -> R.string.accent_ember
        RoveAccent.Amber -> R.string.accent_amber
        RoveAccent.Moss -> R.string.accent_moss
        RoveAccent.Tide -> R.string.accent_tide
        RoveAccent.Iris -> R.string.accent_iris
        RoveAccent.Rose -> R.string.accent_rose
        RoveAccent.Ink -> R.string.accent_ink
    }
