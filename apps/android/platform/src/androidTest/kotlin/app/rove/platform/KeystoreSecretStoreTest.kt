package app.rove.platform

import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.rove.ffi.SecretPersistence
import app.rove.ffi.SecretStoreFailure
import java.io.File
import java.security.KeyStore
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Runs against the real Android Keystore of the device or emulator. */
@RunWith(AndroidJUnit4::class)
class KeystoreSecretStoreTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val directory = File(context.noBackupFilesDir, "secret-store-test")

    @Before
    @After
    fun clean() {
        directory.deleteRecursively()
        loseKey()
    }

    /** Each one is like the store after a restart, because nothing is kept in memory. */
    private fun store() = KeystoreSecretStore(directory, ALIAS)

    private fun loseKey() = KeyStore.getInstance("AndroidKeyStore").run {
        load(null)
        deleteEntry(ALIAS)
    }

    private fun sealed(reference: String) = File(directory, "$reference.sealed")

    private fun assertCorrupt(reference: String) {
        assertThrows(SecretStoreFailure.Corrupt::class.java) { store().get(reference) }
    }

    @Test
    fun aSecretSurvivesARestartAndIsReplacedAndDeleted() {
        assertNull(store().get("a"))
        store().set("a", "first".encodeToByteArray())
        assertArrayEquals("first".encodeToByteArray(), store().get("a"))
        store().set("a", "second".encodeToByteArray())
        assertArrayEquals("second".encodeToByteArray(), store().get("a"))
        store().delete("a")
        assertNull(store().get("a"))
        store().delete("a")
        assertEquals(SecretPersistence.PERSISTENT, store().persistence())
    }

    @Test
    fun everyKindOfSecretAndReferenceComesBackUnchanged() {
        val secrets = listOf(byteArrayOf(), byteArrayOf(0), ByteArray(4_096) { it.toByte() })
        for (reference in listOf(".", "..", "A-b_c.9", "x".repeat(128))) {
            for (secret in secrets) {
                // The store wipes what it is given.
                store().set(reference, secret.copyOf())
                assertArrayEquals(secret, store().get(reference))
            }
        }
        assertEquals(4, directory.list()?.size)
    }

    @Test
    fun theFileHoldsNoSecretAndNoTwoAreAlike() {
        val secret = "canary-canary-canary"
        store().set("a", secret.encodeToByteArray())
        val first = sealed("a").readBytes()
        assertFalse(secret in String(first, Charsets.ISO_8859_1))
        store().set("a", secret.encodeToByteArray())
        assertFalse(first.contentEquals(sealed("a").readBytes()))
    }

    @Test
    fun aChangedFileIsReportedAsCorrupt() {
        store().set("a", "secret".encodeToByteArray())
        val good = sealed("a").readBytes()
        for (position in good.indices) {
            val bad = good.copyOf()
            bad[position] = (bad[position].toInt() xor 1).toByte()
            sealed("a").writeBytes(bad)
            assertCorrupt("a")
        }
        for (length in listOf(0, 1, 13, good.size - 1)) {
            sealed("a").writeBytes(good.copyOf(length))
            assertCorrupt("a")
        }
        sealed("a").writeBytes(good)
        assertArrayEquals("secret".encodeToByteArray(), store().get("a"))
    }

    @Test
    fun aFileUnderAnotherNameIsReportedAsCorrupt() {
        store().set("a", "secret".encodeToByteArray())
        sealed("a").copyTo(sealed("b"))
        assertCorrupt("b")
    }

    @Test
    fun aLostKeyIsReportedAndSigningInAgainRepairsIt() {
        store().set("a", "old".encodeToByteArray())
        store().set("b", "old".encodeToByteArray())
        loseKey()
        assertCorrupt("a")
        store().set("a", "new".encodeToByteArray())
        assertArrayEquals("new".encodeToByteArray(), store().get("a"))
        assertCorrupt("b")
        store().delete("b")
        assertNull(store().get("b"))
    }

    @Test
    fun aReferenceCannotLeaveTheDirectory() {
        for (reference in listOf("", "../a", "a/b", "a\u0000", "x".repeat(129))) {
            assertThrows(SecretStoreFailure.Other::class.java) { store().set(reference, byteArrayOf(1)) }
        }
        assertFalse(directory.exists())
    }

    @Test
    fun severalThreadsCanUseIt() {
        val store = store()
        val failures = mutableListOf<Throwable>()
        val threads = List(8) { number ->
            thread {
                runCatching {
                    repeat(5) { round ->
                        val secret = "$number-$round".encodeToByteArray()
                        store.set("thread-$number", secret.copyOf())
                        assertArrayEquals(secret, store.get("thread-$number"))
                    }
                }.onFailure { synchronized(failures) { failures += it } }
            }
        }
        threads.forEach(Thread::join)
        assertEquals(emptyList<Throwable>(), failures)
    }

    @Test
    fun theAppKeepsSecretsWhereAndroidMakesNoBackup() {
        val reference = "backup-test"
        val store = KeystoreSecretStore(context)
        store.set(reference, byteArrayOf(1))
        val file = File(context.noBackupFilesDir, "secrets/$reference.sealed")
        val exists = file.exists()
        store.delete(reference)
        assertTrue(exists)
        assertFalse(file.exists())
    }

    private companion object {
        const val ALIAS = "app.rove.secrets.test"
    }
}
