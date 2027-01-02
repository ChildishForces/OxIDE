// The phone's keys for one paired Mac (ADR 0026): a channel key, which signs
// every TLS handshake, and an act key, which signs every answer, prompt and
// stop and needs the owner's biometrics. Both are P-256 keys made at pairing
// in the phone's secure hardware (StrongBox where there is one, else its
// trusted environment), usable on this phone only; their private halves never
// leave it, and Rust only ever asks them for signatures (`EnclaveKey`).
//
// iOS lets the act key use the check the app was unlocked with until it quits
// (D-1797295529). Android's keys know only of time: this one works for 12
// hours after a strong biometric check, the app's own at launch among them,
// then asks for another (the maintainer's choice). A new fingerprint or face
// on the phone ends it: the phone pairs again.

package com.childishforces.oxide.companion.security

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyInfo
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.UserNotAuthenticatedException
import com.childishforces.oxide.companion.core.EnclaveKey
import com.childishforces.oxide.companion.core.KeyException
import com.childishforces.oxide.companion.support.Development
import com.childishforces.oxide.companion.support.Device
import com.childishforces.oxide.companion.support.PlainException
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.ProviderException
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec

enum class KeyRole { Channel, Act }

object Keys {
    /** How long the act key works after a biometric check. */
    private const val VALID_SECONDS = 12 * 60 * 60
    private const val KEYSTORE = "AndroidKeyStore"

    private val store: KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun alias(role: KeyRole, pairing: String) =
        "oxide-companion.${role.name.lowercase()}.$pairing"

    /**
     * Makes both keys for a new pairing, named by [pairing] (the paired Mac's
     * id in the app's store).
     */
    fun create(pairing: String) {
        try {
            make(KeyRole.Channel, pairing)
            make(KeyRole.Act, pairing)
        } catch (e: Exception) {
            delete(pairing)
            throw e
        }
    }

    /**
     * Erases both keys for a pairing (revocation, forgetting a Mac, a pairing
     * that didn't finish).
     */
    fun delete(pairing: String) {
        for (role in KeyRole.entries) runCatching { store.deleteEntry(alias(role, pairing)) }
    }

    fun exists(pairing: String): Boolean =
        runCatching { store.containsAlias(alias(KeyRole.Channel, pairing)) }.getOrDefault(false)

    /** The key as Rust sees it. */
    fun enclaveKey(role: KeyRole, pairing: String, macName: String): EnclaveKey =
        PairingKey(role, pairing, macName)

    internal fun private(role: KeyRole, pairing: String): PrivateKey? =
        store.getKey(alias(role, pairing), null) as? PrivateKey

    /** The public key, as the core takes it: `04 ‖ x ‖ y`. */
    internal fun point(role: KeyRole, pairing: String): ByteArray? {
        val key = store.getCertificate(alias(role, pairing))?.publicKey as? ECPublicKey ?: return null
        return byteArrayOf(4) + fixed(key.w.affineX) + fixed(key.w.affineY)
    }

    private fun make(role: KeyRole, pairing: String) {
        val gated = role == KeyRole.Act && (!Development.ON || Presence.hasBiometrics)
        if (role == KeyRole.Act && gated && !Presence.hasBiometrics) {
            throw PlainException(
                "OxIDE confirms what you send with your fingerprint or face, and this ${Device.name} has none set up that it can use. Add one in Settings, then pair again.")
        }
        try {
            generate(role, pairing, gated, strongBox = true)
        } catch (_: ProviderException) {
            // No StrongBox, or one that can't make this key.
            try {
                generate(role, pairing, gated, strongBox = false)
            } catch (e: Exception) {
                throw PlainException("Couldn't make a key in this ${Device.name}'s secure hardware (${e.message ?: e}).")
            }
        }
        if (!Development.ON && !inHardware(role, pairing)) {
            throw PlainException("This ${Device.name} has no secure hardware to keep OxIDE's keys in.")
        }
    }

    private fun generate(role: KeyRole, pairing: String, gated: Boolean, strongBox: Boolean) {
        val spec = KeyGenParameterSpec.Builder(alias(role, pairing), KeyProperties.PURPOSE_SIGN)
            .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
            .setDigests(KeyProperties.DIGEST_SHA256)
            .setIsStrongBoxBacked(strongBox)
        if (gated) {
            spec.setUserAuthenticationRequired(true)
                .setUserAuthenticationParameters(VALID_SECONDS, KeyProperties.AUTH_BIOMETRIC_STRONG)
                .setInvalidatedByBiometricEnrollment(true)
        }
        KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, KEYSTORE).run {
            initialize(spec.build())
            generateKeyPair()
        }
    }

    private fun inHardware(role: KeyRole, pairing: String): Boolean {
        val key = private(role, pairing) ?: return false
        val info = KeyFactory.getInstance(key.algorithm, KEYSTORE).getKeySpec(key, KeyInfo::class.java)
        return info.securityLevel != KeyProperties.SECURITY_LEVEL_SOFTWARE &&
            info.securityLevel != KeyProperties.SECURITY_LEVEL_UNKNOWN
    }
}

/** A coordinate as 32 bytes, without `BigInteger`'s sign byte. */
internal fun fixed(n: BigInteger): ByteArray {
    val bytes = n.toByteArray()
    return ByteArray(32).also {
        val from = maxOf(0, bytes.size - 32)
        bytes.copyInto(it, 32 - (bytes.size - from), from)
    }
}

/**
 * One of a pairing's keys, for Rust: its public point, and signatures made by
 * the phone's secure hardware. Called on Rust's threads, never the main one.
 */
private class PairingKey(
    private val role: KeyRole,
    private val pairing: String,
    private val macName: String,
) : EnclaveKey {
    // Rust refuses anything but a 65-byte point.
    override fun point(): ByteArray =
        runCatching { Keys.point(role, pairing) }.getOrNull() ?: ByteArray(0)

    override fun sign(message: ByteArray): ByteArray = try {
        signature(message)
    } catch (e: Exception) {
        when {
            role == KeyRole.Act && e.causedBy<UserNotAuthenticatedException>() -> {
                // Unlocked with the PIN rather than biometrics, or too long ago.
                if (!Presence.confirm("Confirm this action for $macName")) throw KeyException.Canceled()
                try {
                    signature(message)
                } catch (e: Exception) {
                    throw failure(e)
                }
            }
            else -> throw failure(e)
        }
    }

    private fun signature(message: ByteArray): ByteArray {
        val key = Keys.private(role, pairing) ?: throw KeyException.Failed("the key is gone")
        return Signature.getInstance("SHA256withECDSA").run {
            initSign(key)
            update(message)
            sign()
        }
    }

    private fun failure(e: Exception): KeyException = when {
        e is KeyException -> e
        e.causedBy<KeyPermanentlyInvalidatedException>() -> KeyException.Failed(
            "The fingerprints or faces on this ${Device.name} have changed, so its key for your Mac no longer works. Forget the Mac in Settings and pair again.")
        else -> KeyException.Failed(e.message ?: "signing failed")
    }
}

private inline fun <reified T : Throwable> Throwable.causedBy(): Boolean =
    generateSequence(this) { it.cause }.take(8).any { it is T }
