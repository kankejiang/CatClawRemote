package com.maozhua.remote.net

import java.math.BigInteger
import java.security.MessageDigest

/**
 * 纯 Kotlin/JVM 的 Ed25519（RFC 8032）实现。
 *
 * 握手阶段每次连接仅需一次签名 / 验签，使用 BigInteger 实现无需引入额外依赖；
 * 公钥编码、签名编码与 ring / RFC 8032 完全一致（见 `DeviceIdentityTest` 固定向量）。
 */
internal object Ed25519 {
    private val TWO: BigInteger = BigInteger.valueOf(2)
    private val P: BigInteger = BigInteger.ONE.shiftLeft(255).subtract(BigInteger.valueOf(19))
    private val L: BigInteger = BigInteger.ONE.shiftLeft(252)
        .add(BigInteger("27742317777372353535851937790883648493"))
    private val D: BigInteger = BigInteger.valueOf(-121665)
        .multiply(BigInteger.valueOf(121666).modInverse(P))
        .mod(P)
    private val SQRT_M1: BigInteger =
        TWO.modPow(P.subtract(BigInteger.ONE).shiftRight(2), P)
    private val BASE_Y: BigInteger =
        BigInteger.valueOf(4).multiply(BigInteger.valueOf(5).modInverse(P)).mod(P)
    private val BASE_X: BigInteger = recoverX(BASE_Y, false)
        ?: error("无法恢复 Ed25519 基点")
    private val BASE: Point = Point(BASE_X, BASE_Y, BigInteger.ONE, BASE_X.multiply(BASE_Y).mod(P))

    private data class Point(
        val x: BigInteger,
        val y: BigInteger,
        val z: BigInteger,
        val t: BigInteger,
    )

    /** 由 32 字节种子推导 32 字节 Ed25519 公钥。 */
    fun publicKey(seed: ByteArray): ByteArray {
        val (scalar) = expandSeed(seed)
        return encodePoint(scalarMultiply(scalar, BASE))
    }

    /** 对消息签名，返回 64 字节 Ed25519 签名（R || S）。 */
    fun sign(seed: ByteArray, message: ByteArray): ByteArray {
        val (scalar, prefix) = expandSeed(seed)
        val publicKey = encodePoint(scalarMultiply(scalar, BASE))
        val r = fromLittleEndian(sha512(prefix, message)).mod(L)
        val rEncoded = encodePoint(scalarMultiply(r, BASE))
        val k = fromLittleEndian(sha512(rEncoded, publicKey, message)).mod(L)
        val s = r.add(k.multiply(scalar)).mod(L)
        return rEncoded + toLittleEndian(s, 32)
    }

    /** 校验 Ed25519 签名。 */
    fun verify(publicKey: ByteArray, message: ByteArray, signature: ByteArray): Boolean {
        if (publicKey.size != 32 || signature.size != 64) return false
        val aPoint = decodePoint(publicKey) ?: return false
        val rBytes = signature.copyOfRange(0, 32)
        val rPoint = decodePoint(rBytes) ?: return false
        val s = fromLittleEndian(signature.copyOfRange(32, 64))
        if (s >= L) return false
        val k = fromLittleEndian(sha512(rBytes, publicKey, message)).mod(L)
        val lhs = encodePoint(scalarMultiply(s, BASE))
        val rhs = encodePoint(pointAdd(rPoint, scalarMultiply(k, aPoint)))
        return lhs.contentEquals(rhs)
    }

    private fun expandSeed(seed: ByteArray): Pair<BigInteger, ByteArray> {
        require(seed.size == 32) { "Ed25519 种子必须为 32 字节" }
        val hash = sha512(seed)
        val scalarBytes = hash.copyOfRange(0, 32)
        scalarBytes[0] = (scalarBytes[0].toInt() and 248).toByte()
        scalarBytes[31] = ((scalarBytes[31].toInt() and 127) or 64).toByte()
        return fromLittleEndian(scalarBytes) to hash.copyOfRange(32, 64)
    }

    private fun sha512(vararg parts: ByteArray): ByteArray {
        val digest = MessageDigest.getInstance("SHA-512")
        for (part in parts) digest.update(part)
        return digest.digest()
    }

    private fun pointAdd(p1: Point, p2: Point): Point {
        val a = p1.y.subtract(p1.x).multiply(p2.y.subtract(p2.x)).mod(P)
        val b = p1.y.add(p1.x).multiply(p2.y.add(p2.x)).mod(P)
        val c = p1.t.multiply(TWO).multiply(D).multiply(p2.t).mod(P)
        val d = p1.z.multiply(TWO).multiply(p2.z).mod(P)
        val e = b.subtract(a).mod(P)
        val f = d.subtract(c).mod(P)
        val g = d.add(c).mod(P)
        val h = b.add(a).mod(P)
        return Point(
            e.multiply(f).mod(P),
            g.multiply(h).mod(P),
            f.multiply(g).mod(P),
            e.multiply(h).mod(P),
        )
    }

    private fun pointDouble(p: Point): Point {
        val a = p.x.multiply(p.x).mod(P)
        val b = p.y.multiply(p.y).mod(P)
        val c = p.z.multiply(p.z).multiply(TWO).mod(P)
        val d = a.negate().mod(P)
        val e = p.x.add(p.y).multiply(p.x.add(p.y)).subtract(a).subtract(b).mod(P)
        val g = d.add(b).mod(P)
        val f = g.subtract(c).mod(P)
        val h = d.subtract(b).mod(P)
        return Point(
            e.multiply(f).mod(P),
            g.multiply(h).mod(P),
            f.multiply(g).mod(P),
            e.multiply(h).mod(P),
        )
    }

    private fun scalarMultiply(scalar: BigInteger, point: Point): Point {
        var result = Point(BigInteger.ZERO, BigInteger.ONE, BigInteger.ONE, BigInteger.ZERO)
        var addend = point
        var n = scalar
        while (n.signum() > 0) {
            if (n.testBit(0)) result = pointAdd(result, addend)
            addend = pointDouble(addend)
            n = n.shiftRight(1)
        }
        return result
    }

    private fun encodePoint(point: Point): ByteArray {
        val zInv = point.z.modInverse(P)
        val x = point.x.multiply(zInv).mod(P)
        val y = point.y.multiply(zInv).mod(P)
        val out = toLittleEndian(y, 32)
        if (x.testBit(0)) {
            out[31] = (out[31].toInt() or 0x80).toByte()
        }
        return out
    }

    private fun decodePoint(bytes: ByteArray): Point? {
        if (bytes.size != 32) return null
        val sign = ((bytes[31].toInt() shr 7) and 1) == 1
        val copy = bytes.copyOf()
        copy[31] = (copy[31].toInt() and 0x7f).toByte()
        val y = fromLittleEndian(copy)
        if (y >= P) return null
        val x = recoverX(y, sign) ?: return null
        return Point(x, y, BigInteger.ONE, x.multiply(y).mod(P))
    }

    private fun recoverX(y: BigInteger, sign: Boolean): BigInteger? {
        if (y.signum() < 0 || y >= P) return null
        val y2 = y.multiply(y).mod(P)
        val x2 = y2.subtract(BigInteger.ONE)
            .multiply(D.multiply(y2).add(BigInteger.ONE).modInverse(P))
            .mod(P)
        if (x2.signum() == 0) {
            return if (sign) null else BigInteger.ZERO
        }
        var x = x2.modPow(P.add(BigInteger.valueOf(3)).shiftRight(3), P)
        if (x.multiply(x).mod(P) != x2) {
            x = x.multiply(SQRT_M1).mod(P)
        }
        if (x.multiply(x).mod(P) != x2) return null
        if (x.testBit(0) != sign) {
            x = P.subtract(x)
        }
        return x
    }

    private fun fromLittleEndian(bytes: ByteArray): BigInteger {
        val reversed = ByteArray(bytes.size)
        for (i in bytes.indices) reversed[bytes.size - 1 - i] = bytes[i]
        return BigInteger(1, reversed)
    }

    private fun toLittleEndian(value: BigInteger, length: Int): ByteArray {
        val raw = value.toByteArray()
        val out = ByteArray(length)
        val count = minOf(raw.size, length)
        for (i in 0 until count) {
            out[i] = raw[raw.size - 1 - i]
        }
        return out
    }
}
