package com.maozhua.remote.net

import okhttp3.Dns
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress
import java.net.UnknownHostException
import javax.net.ssl.SSLException

class DirectTlsTest {
    @Test
    fun parseDirectEndpoint_wssDomainWithPortAndDefaultPath() {
        val endpoint = DirectEndpoint.parse("wss://Desktop.Example.Test.:8443/ws")!!
        assertEquals("wss", endpoint.scheme)
        assertEquals("desktop.example.test", endpoint.host)
        assertEquals(8443, endpoint.port)
        assertEquals("/ws", endpoint.path)
        assertTrue(endpoint.explicitPort)
        assertTrue(endpoint.isSecure)
        assertFalse(endpoint.isIpLiteral)
        assertEquals("desktop.example.test:8443", endpoint.tofuKey)
        assertEquals("wss://desktop.example.test:8443/ws", endpoint.url)
    }

    @Test
    fun parseDirectEndpoint_defaultPortsAndPaths() {
        val wssDefault = DirectEndpoint.parse("wss://pc.example.com")!!
        assertEquals(443, wssDefault.port)
        assertEquals("/ws", wssDefault.path)
        assertFalse(wssDefault.explicitPort)

        val trailingSlash = DirectEndpoint.parse("ws://10.0.0.110:8080/")!!
        assertEquals("ws", trailingSlash.scheme)
        assertEquals(8080, DirectEndpoint.parse("ws://10.0.0.110")!!.port)
        assertEquals("/ws", trailingSlash.path)
        assertEquals("/custom", DirectEndpoint.parse("wss://pc.example.com:8443/custom")!!.path)

        val legacy = DirectEndpoint.parse("10.0.0.110:8080")!!
        assertEquals("ws://10.0.0.110:8080/ws", legacy.url)
        assertFalse(legacy.isSecure)

        // 极简输入：只填 IP 或域名（含 DDNS 域名）时默认 ws:// + 8080 端口。
        val bareIpv4 = DirectEndpoint.parse("10.0.0.110")!!
        assertEquals("ws://10.0.0.110:8080/ws", bareIpv4.url)
        assertTrue(bareIpv4.isIpLiteral)
        val bareDomain = DirectEndpoint.parse("home.example.org")!!
        assertEquals("ws://home.example.org:8080/ws", bareDomain.url)
        assertFalse(bareDomain.isIpLiteral)
        assertFalse(bareDomain.isSecure)
    }

    @Test
    fun parseDirectEndpoint_ipv6LiteralAndInvalidInputs() {
        val ipv6 = DirectEndpoint.parse("wss://[2408:8207::1]:8443/ws")!!
        assertEquals("2408:8207::1", ipv6.host)
        assertEquals("[2408:8207::1]", ipv6.hostForUrl)
        assertEquals("wss://[2408:8207::1]:8443/ws", ipv6.url)
        assertTrue(ipv6.isIpLiteral)
        assertTrue(ipv6.isSecure)

        val bareIpv6 = DirectEndpoint.parse("2408:8207::1")!!
        assertEquals("ws", bareIpv6.scheme)
        assertEquals(8080, bareIpv6.port)
        assertEquals("ws://[2408:8207::1]:8080/ws", bareIpv6.url)
        assertTrue(bareIpv6.isIpLiteral)

        val bracketedPort = DirectEndpoint.parse("[2408:8207::1]:9000")!!
        assertEquals(9000, bracketedPort.port)
        assertEquals("ws://[2408:8207::1]:9000/ws", bracketedPort.url)

        val ipv4 = DirectEndpoint.parse("wss://10.0.0.110:8443/ws")!!
        assertTrue(ipv4.isIpLiteral)
        assertTrue(ipv4.isSecure)

        assertNull(DirectEndpoint.parse(""))
        assertNull(DirectEndpoint.parse("https://pc.example.com/ws"))
        assertNull(DirectEndpoint.parse("wss://"))
        assertNull(DirectEndpoint.parse("wss://pc.example.com:99999/ws"))
        assertNull(DirectEndpoint.parse("wss://[2408:8207::1/ws"))
        assertNull(DirectEndpoint.parse("wss://[zzzz::1]:8443/ws"))
        assertNull(DirectEndpoint.parse("wss://2408:8207::1:99999/ws"))
    }

    @Test
    fun normalizeFingerprint_acceptsColonsSpacesAndUpperCase() {
        val raw = "FC:DA:CA:0A:63:35:34:5E:BB:F4:ED:0B:10:A3:35:08:F8:9E:BE:5A:82:BC:D4:E2:D2:AC:28:4D:44:FA:E2:29"
        val normalized = DirectTls.normalizeFingerprint(raw)!!
        assertEquals("fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229", normalized)
        assertEquals(normalized, DirectTls.normalizeFingerprint(" fcdaca0a 6335-345e bbf4 ed0b 10a33508 f89ebe5a 82bcd4e2 d2ac284d 44fae229 "))
        assertNull(DirectTls.normalizeFingerprint("abcd"))
        assertNull(DirectTls.normalizeFingerprint("z".repeat(64)))
    }

    @Test
    fun formatFingerprintLines_groupsEightBytesPerLine() {
        val lines = DirectTls.formatFingerprintLines(
            "fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229",
        )
        assertEquals(
            listOf(
                "FC:DA:CA:0A:63:35:34:5E",
                "BB:F4:ED:0B:10:A3:35:08",
                "F8:9E:BE:5A:82:BC:D4:E2",
                "D2:AC:28:4D:44:FA:E2:29",
            ),
            lines,
        )
        assertTrue(DirectTls.formatFingerprintLines("bad").isEmpty())
    }

    @Test
    fun evaluateTofu_distinguishesFirstSeenTrustedAndMismatch() {
        val actual = "fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229"
        val first = DirectTls.evaluateTofu(null, actual)
        assertTrue(first is TofuDecision.FirstSeen)
        assertEquals(actual, (first as TofuDecision.FirstSeen).fingerprint)

        val trusted = DirectTls.evaluateTofu(actual.uppercase(), actual)
        assertTrue(trusted is TofuDecision.Trusted)

        val changed = "00".repeat(32)
        val mismatch = DirectTls.evaluateTofu(actual, changed)
        assertTrue(mismatch is TofuDecision.Mismatch)
        assertEquals(actual, (mismatch as TofuDecision.Mismatch).expected)
        assertEquals(changed, mismatch.actual)
    }

    @Test
    fun resolveDirectHost_splitsAAndAAAA_withReplaceableDns() {
        val queried = ArrayList<String>()
        val v4 = InetAddress.getByAddress(byteArrayOf(10, 0, 0, 110))
        val v6 = InetAddress.getByAddress(
            byteArrayOf(
                0x24, 0x08, 0x82.toByte(), 0x07, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 1,
            ),
        )
        val dns = object : Dns {
            override fun lookup(hostname: String): List<InetAddress> {
                queried.add(hostname)
                return listOf(v4, v6)
            }
        }
        val endpoint = DirectEndpoint.parse("wss://desktop.example.test:8443/ws")!!
        val resolution = resolveDirectHost(endpoint, dns)
        assertEquals(listOf("desktop.example.test"), queried)
        assertFalse(resolution.ipLiteral)
        assertEquals(listOf("10.0.0.110"), resolution.ipv4)
        assertEquals(1, resolution.ipv6.size)
        assertTrue(resolution.ipv6[0].startsWith("2408:8207"))
        assertEquals(listOf(v6.hostAddress), resolution.ipv6)
        assertTrue(resolution.summary().contains("A 10.0.0.110"))
        assertTrue(resolution.summary().contains("AAAA 2408:8207"))
    }

    @Test
    fun resolveDirectHost_ipLiteralSkipsDnsLookup() {
        val dns = object : Dns {
            override fun lookup(hostname: String): List<InetAddress> {
                throw AssertionError("IP 字面量不应触发 DNS 查询")
            }
        }
        val endpoint = DirectEndpoint.parse("wss://10.0.0.110:8443/ws")!!
        val resolution = resolveDirectHost(endpoint, dns)
        assertTrue(resolution.ipLiteral)
        assertEquals(listOf("10.0.0.110"), resolution.ipv4)
        assertTrue(resolution.ipv6.isEmpty())
        assertEquals("IP 直连（未查询 DNS）", resolution.aRecordsText())
        assertEquals("—", resolution.aaaaRecordsText())
    }

    @Test
    fun describeError_preservesFingerprintMismatchAndFriendlyNetworkReason() {
        val mismatch = DirectTls.describeError(
            SSLException("证书指纹不匹配: 期望 aa，实际 bb"),
        )
        assertEquals("证书指纹不匹配: 期望 aa，实际 bb", mismatch)
        assertTrue(DirectTls.describeError(UnknownHostException("no such host")).startsWith("域名解析失败："))
    }
}
