package app.rove.platform

import android.content.Context
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.rove.ffi.AppPaths
import app.rove.ffi.NewSource
import app.rove.ffi.RoveCore
import app.rove.ffi.SecretPersistence
import java.io.File
import java.io.FileNotFoundException
import java.security.KeyStore
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The real core on the device: that it works with the secret store, and how fast it answers (spike S1). */
@RunWith(AndroidJUnit4::class)
class CoreTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val folder = File(context.noBackupFilesDir, "core-test")

    @Before
    @After
    fun clean() {
        folder.deleteRecursively()
        KeyStore.getInstance("AndroidKeyStore").run {
            load(null)
            deleteEntry(ALIAS)
        }
    }

    private suspend fun open(): RoveCore {
        val path = folder.path
        val secrets = KeystoreSecretStore(File(folder, "secrets"), ALIAS)
        return RoveCore.open(AppPaths(path, path, path, path), secrets, listener = null)
    }

    private fun secretFiles() = File(folder, "secrets").list().orEmpty().size

    @Test
    fun aLoginGoesThroughTheCoreIntoTheSecretStore() = runBlocking {
        val first = open()
        assertEquals(SecretPersistence.PERSISTENT, first.secretState().persistence)
        assertNull(first.secretState().fallback)
        val id = first.addSource(NewSource("test", "Home", "{}", credential = "canary-password"))
        first.shutdown()
        assertEquals(1, secretFiles())
        folder.walk().filter(File::isFile).forEach { file ->
            assertTrue(file.name, "canary-password" !in file.readText(Charsets.ISO_8859_1))
        }

        val second = open()
        assertTrue(second.sources().single().hasCredential)
        second.removeSource(id)
        second.shutdown()
        assertEquals(0, secretFiles())
    }

    @Test
    fun spikeS1() = runBlocking {
        val seeded = try {
            context().assets.open(DATABASE)
        } catch (_: FileNotFoundException) {
            null
        }
        assumeTrue("no seeded library was built in", seeded != null)
        folder.mkdirs()
        seeded?.use { from -> File(folder, DATABASE).outputStream().use(from::copyTo) }
        PageBench(folder.path).run().forEach { line -> Log.i("RoveBench", line) }
    }

    /** The test package, which holds the assets. */
    private fun context(): Context = InstrumentationRegistry.getInstrumentation().context

    private companion object {
        const val ALIAS = "app.rove.secrets.core-test"
        const val DATABASE = "rove.db"
    }
}
