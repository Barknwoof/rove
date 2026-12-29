package app.rove.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import app.rove.ui.theme.RoveSpacing
import app.rove.ui.theme.RoveTheme
import app.rove.ui.theme.RoveType

/** The scrolling body of a section, left aligned. */
@Composable
fun Page(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(RoveSpacing.Lg),
        verticalArrangement = Arrangement.spacedBy(RoveSpacing.Xxl),
        content = content,
    )
}

/** A heading and what belongs to it. */
@Composable
fun PageGroup(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(RoveSpacing.Sm)) {
        Text(
            text = title,
            style = RoveType.Heading,
            color = RoveTheme.colours.textPrimary,
            modifier = Modifier.semantics { heading() },
        )
        content()
    }
}

@Composable
fun BodyText(text: String, modifier: Modifier = Modifier) {
    Text(text = text, style = RoveType.Body, color = RoveTheme.colours.textSecondary, modifier = modifier)
}
