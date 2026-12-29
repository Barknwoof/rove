package app.rove.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.rove.BuildConfig
import app.rove.R
import app.rove.platform.CoreState
import app.rove.ui.components.BodyText
import app.rove.ui.components.Page
import app.rove.ui.components.PageGroup

@Composable
fun AboutScreen(core: CoreState, modifier: Modifier = Modifier) {
    Page(modifier) {
        PageGroup(stringResource(R.string.app_name)) {
            when (core) {
                CoreState.Opening -> BodyText(stringResource(R.string.about_opening))
                is CoreState.Open -> {
                    BodyText(stringResource(R.string.about_version, core.version.version))
                    BodyText(stringResource(R.string.about_library_format, core.version.schema))
                }
                is CoreState.Failed -> {
                    BodyText(stringResource(R.string.about_version, BuildConfig.VERSION_NAME))
                    BodyText(stringResource(R.string.library_failed_title))
                }
            }
            BodyText(stringResource(R.string.about_description))
        }
        PageGroup(stringResource(R.string.about_icons)) {
            BodyText(stringResource(R.string.about_icons_licence))
        }
    }
}
