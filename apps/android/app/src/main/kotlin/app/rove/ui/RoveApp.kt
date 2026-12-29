package app.rove.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.PermanentDrawerSheet
import androidx.compose.material3.PermanentNavigationDrawer
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.rove.R
import app.rove.platform.CoreState
import app.rove.ui.screens.AboutScreen
import app.rove.ui.screens.LibraryScreen
import app.rove.ui.screens.SettingsScreen
import app.rove.ui.theme.RoveAccent
import app.rove.ui.theme.RoveSpacing
import app.rove.ui.theme.RoveTheme
import app.rove.ui.theme.RoveType
import app.rove.ui.theme.ThemeChoice
import kotlinx.coroutines.launch

/** From this width the sections stay visible beside the content. The lower bound of Android's expanded width class. */
private val WideLayout = 840.dp

@Composable
fun RoveApp(core: CoreState) {
    var section by rememberSaveable { mutableStateOf(Section.Home) }
    var theme by rememberSaveable { mutableStateOf(ThemeChoice.System) }
    var accent by rememberSaveable { mutableStateOf(RoveAccent.Default) }

    RoveTheme(theme = theme, accent = accent) {
        BackHandler(enabled = section != Section.Home) { section = Section.Home }
        Shell(section = section, onSection = { section = it }) { modifier ->
            when (section) {
                Section.Settings -> SettingsScreen(
                    theme = theme,
                    onTheme = { theme = it },
                    accent = accent,
                    onAccent = { accent = it },
                    modifier = modifier,
                )
                Section.About -> AboutScreen(core = core, modifier = modifier)
                else -> LibraryScreen(section = section, core = core, modifier = modifier)
            }
        }
    }
}

@Composable
private fun Shell(section: Section, onSection: (Section) -> Unit, content: @Composable (Modifier) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        if (maxWidth >= WideLayout) {
            PermanentNavigationDrawer(
                drawerContent = { PermanentDrawerSheet { SectionList(section, onSection) } },
            ) {
                SectionFrame(section, onMenu = null, content = content)
            }
        } else {
            val drawer = rememberDrawerState(DrawerValue.Closed)
            val scope = rememberCoroutineScope()
            ModalNavigationDrawer(
                drawerState = drawer,
                drawerContent = {
                    ModalDrawerSheet(drawerState = drawer) {
                        SectionList(section) {
                            onSection(it)
                            scope.launch { drawer.close() }
                        }
                    }
                },
            ) {
                SectionFrame(section, onMenu = { scope.launch { drawer.open() } }, content = content)
            }
        }
    }
}

@Composable
private fun SectionList(current: Section, onSection: (Section) -> Unit) {
    // A plain column in a scroll container: fifteen rows do not need a lazy list.
    Column(
        Modifier
            .verticalScroll(rememberScrollState())
            .padding(RoveSpacing.Md),
    ) {
        Section.entries.forEach { section ->
            section.group?.let { group ->
                Text(
                    text = stringResource(group),
                    style = RoveType.Caption,
                    color = RoveTheme.colours.textSecondary,
                    modifier = Modifier
                        .padding(start = RoveSpacing.Md, top = RoveSpacing.Xl, bottom = RoveSpacing.Sm)
                        .semantics { heading() },
                )
            }
            val selected = section == current
            NavigationDrawerItem(
                label = {
                    Text(
                        text = stringResource(section.title),
                        style = if (selected) RoveType.LabelStrong else RoveType.Label,
                    )
                },
                icon = {
                    Icon(
                        painter = painterResource(section.icon),
                        contentDescription = null,
                        tint = if (selected) RoveTheme.accent.accent else RoveTheme.colours.textSecondary,
                    )
                },
                selected = selected,
                onClick = { onSection(section) },
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SectionFrame(section: Section, onMenu: (() -> Unit)?, content: @Composable (Modifier) -> Unit) {
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        text = stringResource(section.title),
                        style = RoveType.Title,
                        modifier = Modifier.semantics { heading() },
                    )
                },
                navigationIcon = {
                    if (onMenu != null) {
                        IconButton(onClick = onMenu) {
                            Icon(painterResource(R.drawable.ic_menu), stringResource(R.string.open_sections))
                        }
                    }
                },
            )
        },
    ) { insets ->
        content(Modifier.padding(insets))
    }
}
