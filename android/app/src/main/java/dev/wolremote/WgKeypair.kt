package dev.wolremote

import android.util.Base64
import java.math.BigInteger
import java.security.SecureRandom

/**
 * Generador mínimo de pares de claves WireGuard (X25519 / RFC 7748) en Kotlin puro.
 * Sin dependencias externas ni librerías nativas; compatible con Android API 26+.
 */
object WgKeypair {

    data class Keypair(
        val privateKeyBase64: String,
        val publicKeyBase64: String,
    )

    private val P: BigInteger = BigInteger.ONE.shiftLeft(255).subtract(BigInteger.valueOf(19))
    private val A24: BigInteger = BigInteger.valueOf(121665)
    private val BASE_POINT = ByteArray(32).apply { this[0] = 9 }

    fun generate(): Keypair {
        val priv = ByteArray(32)
        SecureRandom().nextBytes(priv)
        clamp(priv)
        val pub = x25519(priv, BASE_POINT)
        return Keypair(
            privateKeyBase64 = Base64.encodeToString(priv, Base64.NO_WRAP),
            publicKeyBase64 = Base64.encodeToString(pub, Base64.NO_WRAP),
        )
    }

    internal fun clamp(k: ByteArray) {
        k[0] = (k[0].toInt() and 248).toByte()
        k[31] = ((k[31].toInt() and 127) or 64).toByte()
    }

    internal fun x25519(scalar: ByteArray, uBytes: ByteArray): ByteArray {
        val k = decodeLittleEndian(scalar)
        val u = decodeLittleEndian(uBytes, maskTopBit = true)

        var x1 = u
        var x2 = BigInteger.ONE
        var z2 = BigInteger.ZERO
        var x3 = u
        var z3 = BigInteger.ONE
        var swap = 0

        for (t in 254 downTo 0) {
            val kt = if (k.testBit(t)) 1 else 0
            swap = swap xor kt
            if (swap != 0) {
                var tmp = x2; x2 = x3; x3 = tmp
                tmp = z2; z2 = z3; z3 = tmp
            }
            swap = kt

            val a = x2.add(z2).mod(P)
            val aa = a.multiply(a).mod(P)
            val b = x2.subtract(z2).mod(P)
            val bb = b.multiply(b).mod(P)
            val e = aa.subtract(bb).mod(P)
            val c = x3.add(z3).mod(P)
            val d = x3.subtract(z3).mod(P)
            val da = d.multiply(a).mod(P)
            val cb = c.multiply(b).mod(P)

            x3 = da.add(cb).mod(P).let { it.multiply(it).mod(P) }
            z3 = x1.multiply(da.subtract(cb).mod(P).let { it.multiply(it).mod(P) }).mod(P)
            x2 = aa.multiply(bb).mod(P)
            z2 = e.multiply(aa.add(A24.multiply(e).mod(P)).mod(P)).mod(P)
        }

        if (swap != 0) {
            val tmpX = x2; x2 = x3; x3 = tmpX
            val tmpZ = z2; z2 = z3; z3 = tmpZ
        }

        val invZ2 = z2.modPow(P.subtract(BigInteger.valueOf(2)), P)
        val result = x2.multiply(invZ2).mod(P)
        return encodeLittleEndian(result)
    }

    private fun decodeLittleEndian(bytes: ByteArray, maskTopBit: Boolean = false): BigInteger {
        val copy = bytes.copyOf(32)
        if (maskTopBit) {
            copy[31] = (copy[31].toInt() and 127).toByte()
        }
        val be = ByteArray(32)
        for (i in 0 until 32) {
            be[31 - i] = copy[i]
        }
        return BigInteger(1, be)
    }

    private fun encodeLittleEndian(value: BigInteger): ByteArray {
        val raw = value.mod(P).toByteArray()
        val out = ByteArray(32)
        var j = 0
        for (i in raw.size - 1 downTo 0) {
            if (j >= 32) break
            out[j++] = raw[i]
        }
        return out
    }
}
