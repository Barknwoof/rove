package app.rove

import android.app.Application
import app.rove.platform.CoreHost
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

class RoveApplication : Application() {
    /** Lives as long as the process, so that turning the screen does not open the library again. */
    val core: CoreHost by lazy { CoreHost(this, CoroutineScope(SupervisorJob() + Dispatchers.Default)) }
}
