package app.rove.platform

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import app.rove.ffi.PlatformSecretStore
import app.rove.ffi.SecretPersistence
import app.rove.ffi.SecretStoreFailure
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Seals each secret with an AES-GCM key that never leaves the Android Keystore, and keeps the result in a file that
 * Android does not back up.
 *
 * The key needs no unlocked screen, because music goes on while the device is locked. Make only one store for a
 * directory and an alias.
 */
class KeystoreSecretStore internal constructor(
    private val directory: File,
    private val alias: String,
) : PlatformSecretStore {
    constructor(context: Context) : this(File(context.noBackupFilesDir, "secrets"), "app.rove.secrets")

    @Synchronized
    override fun set(reference: String, secret: ByteArray) = guarded {
        val sealed = try {
            seal(reference, secret, key() ?: newKey())
        } catch (_: LostKey) {
            // Nothing sealed with the old key can be read any more, so a new one loses nothing.
            seal(reference, secret, newKey())
        } finally {
            secret.fill(0)
        }
        write(file(reference), sealed)
    }

    @Synchronized
    override fun get(reference: String): ByteArray? = guarded {
        val sealed = try {
            file(reference).readFully()
        } catch (_: FileNotFoundException) {
            return@guarded null
        }
        try {
            open(reference, sealed, key() ?: throw LostKey())
        } catch (_: LostKey) {
            throw SecretStoreFailure.Corrupt()
        }
    }

    @Synchronized
    override fun delete(reference: String) = guarded {
        val file = file(reference)
        file.delete()
        if (file.baseFile.exists()) throw SecretStoreFailure.Other()
    }

    override fun persistence() = SecretPersistence.PERSISTENT

    private fun file(reference: String): AtomicFile {
        // The core promises this. A path must not depend on a promise.
        if (!REFERENCE.matches(reference)) throw SecretStoreFailure.Other()
        return AtomicFile(File(directory, "$reference.sealed"))
    }

    private fun write(file: AtomicFile, sealed: ByteArray) {
        directory.mkdirs()
        val stream = file.startWrite()
        try {
            stream.write(sealed)
        } catch (error: IOException) {
            file.failWrite(stream)
            throw error
        }
        file.finishWrite(stream)
    }

    private fun seal(reference: String, secret: ByteArray, key: SecretKey): ByteArray {
        val cipher = cipher()
        // The keystore picks a new random nonce each time and refuses one from outside.
        usingKey { cipher.init(Cipher.ENCRYPT_MODE, key) }
        check(cipher.iv.size == NONCE_BYTES)
        cipher.updateAAD(boundTo(reference))
        return byteArrayOf(FORMAT) + cipher.iv + cipher.doFinal(secret)
    }

    private fun open(reference: String, sealed: ByteArray, key: SecretKey): ByteArray {
        val body = 1 + NONCE_BYTES
        if (sealed.size < body + TAG_BITS / 8 || sealed[0] != FORMAT) throw SecretStoreFailure.Corrupt()
        val cipher = cipher()
        usingKey { cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, sealed, 1, NONCE_BYTES)) }
        cipher.updateAAD(boundTo(reference))
        return cipher.doFinal(sealed, body, sealed.size - body)
    }

    /** Ties a file to its name, so that swapping two files is noticed. */
    private fun boundTo(reference: String) = byteArrayOf(FORMAT) + reference.encodeToByteArray()

    private fun cipher() = Cipher.getInstance("AES/GCM/NoPadding")

    /** Null when there is no key, either because nothing was stored yet or because the system lost it. */
    private fun key(): SecretKey? = usingKey {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        store.getKey(alias, null) as SecretKey?
    }

    /** Replaces the key, if there is one. */
    private fun newKey(): SecretKey {
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val specification = KeyGenParameterSpec.Builder(alias, purposes)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(KEY_BITS)
            .build()
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(specification)
        return generator.generateKey()
    }

    /** The key exists but will never work again. */
    private class LostKey : Exception()

    private inline fun <T> usingKey(work: () -> T): T = try {
        work()
    } catch (_: KeyPermanentlyInvalidatedException) {
        throw LostKey()
    } catch (error: UnrecoverableKeyException) {
        if (isTransient(error)) throw SecretStoreFailure.Unavailable()
        throw LostKey()
    }

    /** Before Android 13 the system does not say. */
    private fun isTransient(error: Throwable): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return false
        val causes = generateSequence(error) { it.cause }.take(MAX_CAUSES)
        return causes.any { it is android.security.KeyStoreException && it.isTransientFailure }
    }

    /** Turns every failure into one that the core knows. None has a text, so nothing private can leave with it. */
    private inline fun <T> guarded(work: () -> T): T = try {
        work()
    } catch (_: AEADBadTagException) {
        throw SecretStoreFailure.Corrupt()
    } catch (error: GeneralSecurityException) {
        throw if (isTransient(error)) SecretStoreFailure.Unavailable() else SecretStoreFailure.Other()
    } catch (error: ProviderException) {
        throw if (isTransient(error)) SecretStoreFailure.Unavailable() else SecretStoreFailure.Other()
    } catch (_: IOException) {
        throw SecretStoreFailure.Other()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"

        /** The first byte of a file. After it: the nonce, then the sealed secret with its tag. */
        const val FORMAT: Byte = 1
        const val KEY_BITS = 256
        const val NONCE_BYTES = 12
        const val TAG_BITS = 128
        const val MAX_CAUSES = 8
        val REFERENCE = Regex("[A-Za-z0-9._-]{1,128}")
    }
}
