package com.maozhua.remote.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class DeviceIdentityTest {
    private val seed1 = hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
    private val seed2 = hex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
    private val pk1Hex = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    private val pk1Base64 = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="
    private val pk2Base64 = "PUAXw+hDiVqStwqnTRt+vJyYLM8uxJaMwM1V8Sr0Zgw="
    private val sig1Base64 =
        "5VZDAMNgrHKQhuLMgG6CioSHfx645dl02HPgZSJJAVVfuIIVkKM7rMYeOXAc+bRr0lv18FlbviRlUUFDjnoQCw=="
    private val sig2Base64 =
        "kqAJqfDUyrhyDoILX2QlQKKye1QWUD+Ps3YiI+vbadoIWsHkPhWZbkWPNhPQ8R2MOHsurrQwKu6wDSkWErsMAA=="
    private val fpA =
        "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99"
    private val fpANormalized =
        "aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899"
    private val fpB =
        "01:02:03:04:05:06:07:08:09:0a:0b:0c:0d:0e:0f:10:11:12:13:14:15:16:17:18:19:1a:1b:1c:1d:1e:1f:20"

    private fun hex(text: String): ByteArray =
        ByteArray(text.length / 2) { index ->
            text.substring(index * 2, index * 2 + 2).toInt(16).toByte()
        }

    private fun b64(text: String): ByteArray = java.util.Base64.getDecoder().decode(text)

    private fun sampleSdp(fingerprint: String): String =
        "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n" +
            "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n" +
            "a=ice-ufrag:abcd\r\n" +
            "a=fingerprint:sha-256 $fingerprint\r\n" +
            "a=setup:actpass\r\n"

    @Test
    fun ed25519_matchesRfc8032Vectors() {
        assertEquals(pk1Hex, Ed25519.publicKey(seed1).joinToString("") { "%02x".format(it) })
        assertEquals(pk2Base64, java.util.Base64.getEncoder().encodeToString(Ed25519.publicKey(seed2)))

        assertEquals(
            sig1Base64,
            java.util.Base64.getEncoder().encodeToString(Ed25519.sign(seed1, ByteArray(0))),
        )
        assertEquals(
            sig2Base64,
            java.util.Base64.getEncoder().encodeToString(Ed25519.sign(seed2, byteArrayOf(0x72))),
        )

        val sig1 = Ed25519.sign(seed1, ByteArray(0))
        assertTrue(Ed25519.verify(Ed25519.publicKey(seed1), ByteArray(0), sig1))
        assertFalse(Ed25519.verify(Ed25519.publicKey(seed1), byteArrayOf(1), sig1))
        val tampered = sig1.copyOf().also { it[0] = (it[0].toInt() xor 1).toByte() }
        assertFalse(Ed25519.verify(Ed25519.publicKey(seed1), ByteArray(0), tampered))
        assertFalse(Ed25519.verify(Ed25519.publicKey(seed2), ByteArray(0), sig1))
    }

    @Test
    fun identitySignsAndVerifiesSdpFingerprint() {
        val identity = DeviceIdentity.fromSeed(seed1)
        assertEquals(pk1Base64, identity.pubkeyBase64)
        val raw = sampleSdp(fpA)
        val sig = identity.signSdpFingerprint("session-1", "offer", raw)
        assertTrue(sig.startsWith("ed25519:"))

        assertEquals(
            fpANormalized,
            DeviceIdentity.extractDtlsFingerprint(raw),
        )
        val wrapped = """{"type":"offer","sdp":"${raw.replace("\r\n", "\\r\\n")}"}"""
        assertEquals(fpANormalized, DeviceIdentity.extractDtlsFingerprint(wrapped))

        val verified = DeviceIdentity.verifySdpFingerprint(
            pk1Base64, "session-1", "offer", raw, sig,
        )
        assertEquals(fpANormalized, verified)
        assertNotNull(DeviceIdentity.verifySdpFingerprint(pk1Base64, "session-1", "offer", wrapped, sig))

        // 篡改 SDP 指纹、跨 session、跨方向、错误公钥、占位值都应失败。
        assertNull(
            DeviceIdentity.verifySdpFingerprint(
                pk1Base64, "session-1", "offer", sampleSdp(fpB), sig,
            ),
        )
        assertNull(DeviceIdentity.verifySdpFingerprint(pk1Base64, "session-2", "offer", raw, sig))
        assertNull(DeviceIdentity.verifySdpFingerprint(pk1Base64, "session-1", "answer", raw, sig))
        assertNull(DeviceIdentity.verifySdpFingerprint(pk2Base64, "session-1", "offer", raw, sig))
        assertNull(
            DeviceIdentity.verifySdpFingerprint(
                "LAN-POC-HOST-PUBKEY", "session-1", "offer", raw, sig,
            ),
        )
        assertNull(
            DeviceIdentity.verifySdpFingerprint(
                pk1Base64, "session-1", "offer", raw, "lan-poc-unsigned",
            ),
        )
    }

    @Test
    fun keyId_matchesRustKeyIdFormatAndKnownVector() {
        assertEquals("21fe31dfa154a261", DeviceIdentity.keyIdForPubkey(pk1Base64))
        assertNull(DeviceIdentity.keyIdForPubkey("LAN-POC-HOST-PUBKEY"))
        assertNull(DeviceIdentity.keyIdForPubkey("not-base64"))
    }

    @Test
    fun sasCode_matchesRustCrossPlatformVector() {
        val ab = DeviceIdentity.sasCode(pk1Base64, pk2Base64, fpA, fpB)
        val ba = DeviceIdentity.sasCode(pk2Base64, pk1Base64, fpB, fpA)
        assertEquals("609386", ab)
        assertEquals("609386", ba)

        val changed = DeviceIdentity.sasCode(pk1Base64, pk2Base64, fpB, fpB)
        assertTrue(changed != ab)
        assertNull(DeviceIdentity.sasCode("not-base64", pk2Base64, fpA, fpB))
        assertNull(DeviceIdentity.sasCode(pk1Base64, pk2Base64, "short", fpB))
    }

    @Test
    fun identityFile_isPersistedAndValidated() {
        val file = File.createTempFile("mz-identity-test", ".key")
        file.delete()
        try {
            val created = DeviceIdentity.loadOrCreate(file)
            assertTrue(file.exists())
            assertEquals(44, file.readText().trim().length)
            val loaded = DeviceIdentity.loadOrCreate(file)
            assertEquals(created.pubkeyBase64, loaded.pubkeyBase64)

            file.writeText("not-base64!!!")
            try {
                DeviceIdentity.loadOrCreate(file)
                throw AssertionError("损坏的身份文件应加载失败")
            } catch (_: IllegalStateException) {
            }
            file.writeText(java.util.Base64.getEncoder().encodeToString(ByteArray(16)))
            try {
                DeviceIdentity.loadOrCreate(file)
                throw AssertionError("长度错误的种子应加载失败")
            } catch (_: IllegalArgumentException) {
            }
        } finally {
            file.delete()
        }
    }
}
