// Files only this app on this phone can read. Each is encrypted with a key of
// its own (AES-256-GCM), which is itself encrypted by one that never leaves
// Android's Keystore: a transcript would take the Keystore's hardware long to
// encrypt whole.
//
//     1 byte     the format's version
//     12 + 48    the file's key, encrypted by the Keystore's (its nonce first)
//     12 + n     the contents, likewise by the file's key
//
// The Keystore's key is one of two:
// - `Unlocked` works only while the phone is unlocked, as iOS's Data
//   Protection Complete does: for what the Mac's sessions say.
// - `Always` works from the first unlock after a start: for the paired Macs,
//   and for a revocation's marker, which a start must always be able to read.

package com.childishforces.oxide.companion.security

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.io.IOException
import java.security.KeyStore
import java.security.SecureRandom
import java.security.UnrecoverableKeyException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

enum class Vault(private val alias: String) {
    Always("oxide-companion.vault.always"),
    Unlocked("oxide-companion.vault.unlocked");

    /** Writes [bytes] to [file], whole or not at all. Throws when it can't. */
    fun write(file: File, bytes: ByteArray) {
        val own = ByteArray(32).also(random::nextBytes)
        val name = file.name.toByteArray()
        val wrapped = try {
            wrap(own, name)
        } catch (e: Exception) {
            // The key went with the phone's screen lock: what it encrypted is
            // gone, and a new one takes its place. A phone that's locked now
            // is another matter, and only fails.
            if (e !is KeyPermanentlyInvalidatedException && e !is UnrecoverableKeyException) throw e
            store.deleteEntry(alias)
            wrap(own, name)
        }
        val cipher = Cipher.getInstance(AES)
        cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(own, "AES"))
        cipher.updateAAD(name)
        val contents = cipher.doFinal(bytes)
        file.parentFile?.mkdirs()
        val atomic = AtomicFile(file)
        val out = atomic.startWrite()
        try {
            out.write(VERSION)
            out.write(wrapped)
            out.write(cipher.iv)
            out.write(contents)
            atomic.finishWrite(out)
        } catch (e: IOException) {
            atomic.failWrite(out)
            throw e
        }
    }

    /** What [file] holds; null when there's none, or it can't be read now. */
    fun read(file: File): ByteArray? = runCatching {
        val all = AtomicFile(file).readFully()
        require(all.size >= HEAD && all[0].toInt() == VERSION)
        val name = file.name.toByteArray()
        val unwrap = Cipher.getInstance(AES)
        unwrap.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG * 8, all, 1, NONCE))
        unwrap.updateAAD(name)
        val own = unwrap.doFinal(all, 1 + NONCE, 32 + TAG)
        val cipher = Cipher.getInstance(AES)
        val at = 1 + NONCE + 32 + TAG
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(own, "AES"), GCMParameterSpec(TAG * 8, all, at, NONCE))
        cipher.updateAAD(name)
        cipher.doFinal(all, at + NONCE, all.size - at - NONCE)
    }.getOrNull()

    private fun wrap(own: ByteArray, name: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(AES)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(name)
        val wrapped = cipher.doFinal(own)
        return cipher.iv + wrapped
    }

    private fun key(): SecretKey = synchronized(store) {
        (store.getKey(alias, null) as? SecretKey) ?: run {
            val spec = KeyGenParameterSpec
                .Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setUnlockedDeviceRequired(this == Unlocked)
                .build()
            KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).run {
                init(spec)
                generateKey()
            }
        }
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val AES = "AES/GCM/NoPadding"
        const val VERSION = 1
        const val NONCE = 12
        const val TAG = 16
        const val HEAD = 1 + NONCE + 32 + TAG + NONCE + TAG
        val random = SecureRandom()
        val store: KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
    }
}
