package com.maozhua.remote.net

import java.io.File
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.Locale
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Android 设备长期身份（Ed25519）与 DTLS 指纹签名 / 验签（T6.1）。
 *
 * 与 Rust `mz_core::identity` 完全一致：
 * - 身份文件保存 32 字节种子的标准 Base64；
 * - `fingerprint_sig = "ed25519:" + Base64(Ed25519Sign(seed, "mz-fingerprint-v1|<session_id>|<offer|answer>|<fp>"))`；
 * - `<fp>` 为 SDP `a=fingerprint:sha-256` 规范化后的 64 位小写十六进制；
 * - SAS 6 位确认码按公钥排序后对公钥与指纹拼接做 HMAC-SHA256 取模。
 */
class DeviceIdentity private constructor(
    private val seed: ByteArray,
    val pubkeyBytes: ByteArray,
) {
    val pubkeyBase64: String
        get() = Base64.getEncoder().encodeToString(pubkeyBytes)

    /** 对已规范化或带冒号 / 大小写的 DTLS 指纹签名。 */
    fun signFingerprint(sessionId: String, kind: String, fingerprint: String): String {
        val normalized = normalizeFingerprint(fingerprint)
            ?: throw IllegalArgumentException("DTLS 指纹格式无效")
        val message = signatureMessage(sessionId, kind, normalized).toByteArray(Charsets.UTF_8)
        val signature = Ed25519.sign(seed, message)
        return SIGNATURE_PREFIX + Base64.getEncoder().encodeToString(signature)
    }

    /** 从 SDP（原始文本或 JSON 包装）提取 DTLS 指纹并签名。 */
    fun signSdpFingerprint(sessionId: String, kind: String, sdpOrJson: String): String {
        val fingerprint = extractDtlsFingerprint(sdpOrJson)
            ?: throw IllegalArgumentException("SDP 中缺少 sha-256 DTLS 指纹")
        return signFingerprint(sessionId, kind, fingerprint)
    }

    companion object {
        const val IDENTITY_FILE_NAME = "device-identity.key"
        private const val SIGNATURE_PREFIX = "ed25519:"
        private const val FINGERPRINT_CONTEXT = "mz-fingerprint-v1"
        private const val PUBKEY_LEN = 32
        private const val SIGNATURE_LEN = 64
        private const val SEED_LEN = 32
        private val FINGERPRINT_REGEX =
            Regex("a=fingerprint\\s*:\\s*sha-256\\s+([0-9A-Fa-f:]+)", RegexOption.IGNORE_CASE)

        fun generate(): DeviceIdentity {
            val seed = ByteArray(SEED_LEN)
            SecureRandom().nextBytes(seed)
            return fromSeed(seed)
        }

        fun fromSeed(seed: ByteArray): DeviceIdentity {
            require(seed.size == SEED_LEN) { "Ed25519 种子必须为 32 字节" }
            val copy = seed.copyOf()
            return DeviceIdentity(copy, Ed25519.publicKey(copy))
        }

        /** 从文件加载身份；不存在时生成并写入（内容为种子 Base64）。 */
        fun loadOrCreate(file: File): DeviceIdentity {
            if (file.exists()) {
                val text = file.readText().trim()
                val seed = decodeBase64Flexible(text)
                    ?: throw IllegalStateException("设备身份文件不是有效 Base64")
                require(seed.size == SEED_LEN) {
                    "设备身份种子长度无效（需要 32 字节，实际 ${seed.size} 字节）"
                }
                return fromSeed(seed)
            }
            val identity = generate()
            file.parentFile?.mkdirs()
            file.writeText(Base64.getEncoder().encodeToString(identity.seed) + "\n")
            file.setReadable(false, false)
            file.setReadable(true, true)
            file.setWritable(false, false)
            file.setWritable(true, true)
            return identity
        }

        fun normalizeFingerprint(raw: String): String? {
            val cleaned = raw.trim()
                .replace(":", "")
                .replace("-", "")
                .filterNot { it.isWhitespace() }
                .lowercase(Locale.ROOT)
            if (cleaned.length != 64) return null
            if (!cleaned.all { it in '0'..'9' || it in 'a'..'f' }) return null
            return cleaned
        }

        /** 公钥短标识（SHA-256 前 8 字节十六进制），与 Rust `key_id_from_pubkey` / 主机日志 `peer_key` 一致。 */
        fun keyIdForPubkey(pubkeyBase64: String): String? {
            val pubkey = decodeBase64Flexible(pubkeyBase64.trim()) ?: return null
            if (pubkey.size != PUBKEY_LEN) return null
            val digest = MessageDigest.getInstance("SHA-256").digest(pubkey)
            return digest.take(8).joinToString("") { "%02x".format(it) }
        }

        /** 从原始 SDP 或 JSON 包装的 `{"type","sdp"}` 提取并规范化 sha-256 DTLS 指纹。 */
        fun extractDtlsFingerprint(sdpOrJson: String): String? {
            val match = FINGERPRINT_REGEX.find(sdpOrJson) ?: return null
            return normalizeFingerprint(match.groupValues[1])
        }

        /** 使用对端 Ed25519 公钥（Base64）验证 `fingerprint_sig`，成功返回规范化指纹。 */
        fun verifySdpFingerprint(
            peerPubkeyBase64: String,
            sessionId: String,
            kind: String,
            sdpOrJson: String,
            fingerprintSig: String,
        ): String? {
            val pubkey = decodeBase64Flexible(peerPubkeyBase64.trim()) ?: return null
            if (pubkey.size != PUBKEY_LEN) return null
            val fingerprint = extractDtlsFingerprint(sdpOrJson) ?: return null
            val sig = fingerprintSig.trim()
            if (!sig.startsWith(SIGNATURE_PREFIX)) return null
            val signature = decodeBase64Flexible(sig.removePrefix(SIGNATURE_PREFIX)) ?: return null
            if (signature.size != SIGNATURE_LEN) return null
            val message = signatureMessage(sessionId, kind, fingerprint).toByteArray(Charsets.UTF_8)
            return if (Ed25519.verify(pubkey, message, signature)) fingerprint else null
        }

        /** 首次配对 6 位 SAS 确认码（与 Rust `sas_code` 一致）。 */
        fun sasCode(
            pubkeyA: String,
            pubkeyB: String,
            fingerprintA: String,
            fingerprintB: String,
        ): String? {
            val pkA = decodeBase64Flexible(pubkeyA.trim()) ?: return null
            val pkB = decodeBase64Flexible(pubkeyB.trim()) ?: return null
            if (pkA.size != PUBKEY_LEN || pkB.size != PUBKEY_LEN) return null
            val fpA = normalizeFingerprint(fingerprintA)?.let(::hexToBytes) ?: return null
            val fpB = normalizeFingerprint(fingerprintB)?.let(::hexToBytes) ?: return null
            var pk1 = pkA
            var pk2 = pkB
            var fp1 = fpA
            var fp2 = fpB
            val cmp = compareUnsigned(pkA, pkB)
            if (cmp > 0 || (cmp == 0 && compareUnsigned(fpA, fpB) > 0)) {
                pk1 = pkB
                pk2 = pkA
                fp1 = fpB
                fp2 = fpA
            }
            val key = pk1 + pk2
            val message = fp1 + fp2
            val mac = Mac.getInstance("HmacSHA256")
            mac.init(SecretKeySpec(key, "HmacSHA256"))
            val digest = mac.doFinal(message)
            val value = (((digest[0].toLong() and 0xff) shl 24) or
                ((digest[1].toLong() and 0xff) shl 16) or
                ((digest[2].toLong() and 0xff) shl 8) or
                (digest[3].toLong() and 0xff)) % 1_000_000L
            return String.format(Locale.ROOT, "%06d", value)
        }

        private fun signatureMessage(sessionId: String, kind: String, fingerprint: String): String =
            "$FINGERPRINT_CONTEXT|$sessionId|$kind|$fingerprint"

        private fun decodeBase64Flexible(text: String): ByteArray? {
            val trimmed = text.trim()
            if (trimmed.isEmpty()) return null
            return try {
                Base64.getDecoder().decode(trimmed)
            } catch (_: IllegalArgumentException) {
                try {
                    Base64.getDecoder().decode(trimmed.trimEnd('='))
                } catch (_: IllegalArgumentException) {
                    null
                }
            }
        }

        private fun hexToBytes(hex: String): ByteArray? {
            if (hex.length != 64) return null
            val out = ByteArray(32)
            for (i in 0 until 32) {
                val hi = Character.digit(hex[i * 2], 16)
                val lo = Character.digit(hex[i * 2 + 1], 16)
                if (hi < 0 || lo < 0) return null
                out[i] = ((hi shl 4) or lo).toByte()
            }
            return out
        }

        private fun compareUnsigned(a: ByteArray, b: ByteArray): Int {
            val count = minOf(a.size, b.size)
            for (i in 0 until count) {
                val x = a[i].toInt() and 0xff
                val y = b[i].toInt() and 0xff
                if (x != y) return x - y
            }
            return a.size - b.size
        }
    }
}
