package app.rove.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.rove.R
import app.rove.ui.components.BodyText
import app.rove.ui.components.Page
import app.rove.ui.components.PageGroup

@Composable
fun AboutScreen(version: String, modifier: Modifier = Modifier) {
    Page(modifier) {
        PageGroup(stringResource(R.string.app_name)) {
            BodyText(stringResource(R.string.about_version, version))
            BodyText(stringResource(R.string.about_description))
        }
        PageGroup(stringResource(R.string.about_icons)) {
            BodyText(stringResource(R.string.about_icons_licence))
        }
    }
}
