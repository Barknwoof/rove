package app.rove.platform

import android.content.Context
import app.rove.ffi.AppPaths
import app.rove.ffi.CoreException
import app.rove.ffi.CoreVersion
import app.rove.ffi.RoveCore
import app.rove.ffi.coreVersion
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

sealed interface CoreState {
    data object Opening : CoreState

    class Open(val core: RoveCore, val version: CoreVersion) : CoreState

    /** The library was left as it is. Opening is tried again when the app starts the next time. */
    class Failed(val problem: CoreException) : CoreState
}

/**
 * Opens the core once and keeps it for the life of the process. Make only one, because there must be only one core for
 * a data directory.
 */
class CoreHost(context: Context, scope: CoroutineScope) {
    private val context = context.applicationContext
    private val current = MutableStateFlow<CoreState>(CoreState.Opening)

    val state: StateFlow<CoreState> = current.asStateFlow()

    init {
        // Loading the native library and opening the database read from storage.
        scope.launch(Dispatchers.IO) { current.value = open() }
    }

    private suspend fun open(): CoreState = try {
        val core = RoveCore.open(corePaths(context), KeystoreSecretStore(context), listener = null)
        CoreState.Open(core, coreVersion())
    } catch (problem: CoreException) {
        CoreState.Failed(problem)
    }
}

/** Downloads are in the directory that Android never backs up. The manifest of the app turns off the rest. */
internal fun corePaths(context: Context) = AppPaths(
    data = File(context.filesDir, "library").path,
    cache = File(context.cacheDir, "core").path,
    downloads = File(context.noBackupFilesDir, "downloads").path,
    logs = File(context.filesDir, "logs").path,
)
