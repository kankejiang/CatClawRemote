package com.maozhua.remote.net

import android.content.Context
import okhttp3.Dns
import okhttp3.OkHttpClient
import java.net.ConnectException
import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Locale
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SNIHostName
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLException
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

/** 解析后的直连信令地址（`ws://` 或 `wss://`）。 */
data class DirectEndpoint(
    val scheme: String,
    val host: String,
    val port: Int,
    val path: String,
    val explicitPort: Boolean,
) {
    val isSecure: Boolean get() = scheme == "wss"
    val hostForUrl: String get() = if (host.contains(':')) "[$host]" else host
    val authority: String get() = "$hostForUrl:$port"
    val url: String get() = "$scheme://$authority$path"
    /** TOFU 指纹按 `host:port` 固定，忽略端口外的路径差异。 */
    val tofuKey: String get() = "$host:$port"
    val isIpLiteral: Boolean get() = isIpLiteralHost(host)

    companion object {
        /**
         * 解析连接页输入：支持直接填写 IPv4、IPv6、域名（含 DDNS）或完整 ws/wss 地址。
         * 未指定协议时补 `ws://`；ws 缺省端口按猫爪局域网网关默认端口 8080，wss 缺省 443；
         * 缺省路径补 `/ws`。裸 IPv6 字面量按默认端口处理，指定端口请用 `[addr]:port`。
         */
        fun parse(raw: String): DirectEndpoint? {
            var text = raw.trim()
            if (text.isEmpty()) return null
            if (!text.startsWith("ws://", ignoreCase = true) &&
                !text.startsWith("wss://", ignoreCase = true)
            ) {
                if (text.contains("://")) return null
                text = "ws://$text"
            }
            val schemeEnd = text.indexOf("://")
            val scheme = text.substring(0, schemeEnd).lowercase(Locale.ROOT)
            if (scheme != "ws" && scheme != "wss") return null
            val rest = text.substring(schemeEnd + 3)
            val slash = rest.indexOf('/')
            val authority = if (slash >= 0) rest.substring(0, slash) else rest
            val rawPath = if (slash >= 0) rest.substring(slash) else ""
            if (authority.isEmpty()) return null

            val rawHost: String
            val portText: String
            if (authority.startsWith("[")) {
                val close = authority.indexOf(']')
                if (close <= 1) return null
                rawHost = authority.substring(1, close)
                val after = authority.substring(close + 1)
                portText = when {
                    after.isEmpty() -> ""
                    after.startsWith(":") -> after.substring(1)
                    else -> return null
                }
            } else {
                when (authority.count { it == ':' }) {
                    0 -> {
                        rawHost = authority
                        portText = ""
                    }
                    1 -> {
                        val idx = authority.indexOf(':')
                        rawHost = authority.substring(0, idx)
                        portText = authority.substring(idx + 1)
                    }
                    else -> {
                        // 裸 IPv6 字面量（不带端口）；带端口必须使用 [addr]:port。
                        rawHost = authority
                        portText = ""
                    }
                }
            }
            val host = rawHost.trimEnd('.').lowercase(Locale.ROOT)
            if (host.isEmpty() || host.any { it.isWhitespace() }) return null
            if (host.contains(':') && !isValidIpv6Literal(host)) return null
            val defaultPort = if (scheme == "wss") 443 else 8080
            val port = if (portText.isEmpty()) {
                defaultPort
            } else {
                portText.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            }
            val path = when {
                rawPath.isEmpty() -> "/ws"
                rawPath == "/" -> "/ws"
                rawPath.endsWith("/") -> rawPath + "ws"
                else -> rawPath
            }
            return DirectEndpoint(scheme, host, port, path, portText.isNotEmpty())
        }
    }
}

private fun isValidIpv6Literal(host: String): Boolean {
    if (!host.contains(':')) return false
    return try {
        InetAddress.getByName(host) is Inet6Address
    } catch (_: Throwable) {
        false
    }
}

fun isIpLiteralHost(host: String): Boolean {
    if (host.contains(':')) return isValidIpv6Literal(host)
    val parts = host.split('.')
    if (parts.size != 4) return false
    return parts.all { part ->
        part.isNotEmpty() && part.length <= 3 &&
            part.all { it.isDigit() } && part.toInt() in 0..255
    }
}

/** 域名解析结果：显式区分 A（IPv4）与 AAAA（IPv6）记录。 */
data class DnsResolution(
    val host: String,
    val ipLiteral: Boolean,
    val addresses: List<InetAddress>,
    val ipv4: List<String>,
    val ipv6: List<String>,
) {
    fun aRecordsText(): String =
        if (ipLiteral) "IP 直连（未查询 DNS）" else ipv4.joinToString(", ").ifEmpty { "无" }

    fun aaaaRecordsText(): String =
        if (ipLiteral) "—" else ipv6.joinToString(", ").ifEmpty { "无" }

    fun summary(): String = if (ipLiteral) {
        "IP 直连 ${addresses.firstOrNull()?.hostAddress ?: host}"
    } else {
        "A ${ipv4.joinToString(",").ifEmpty { "无" }} · AAAA ${ipv6.joinToString(",").ifEmpty { "无" }}"
    }
}

/** 使用系统 DNS（可由调用方注入自定义 [Dns]）解析，并按地址族分类 A/AAAA。 */
fun resolveDirectHost(endpoint: DirectEndpoint, dns: Dns = Dns.SYSTEM): DnsResolution {
    val addresses = if (endpoint.isIpLiteral) {
        listOf(InetAddress.getByName(endpoint.host))
    } else {
        dns.lookup(endpoint.host)
    }
    val ipv4 = ArrayList<String>()
    val ipv6 = ArrayList<String>()
    for (address in addresses) {
        val text = address.hostAddress ?: continue
        if (address is Inet6Address) ipv6.add(text) else ipv4.add(text)
    }
    return DnsResolution(endpoint.host, endpoint.isIpLiteral, addresses, ipv4, ipv6)
}

/** TLS 探测结果：解析记录 + 服务器叶证书 SHA-256（小写 hex）。 */
data class TlsProbeResult(
    val resolution: DnsResolution,
    val fingerprint: String,
)

/** TOFU（首次信任）决策。 */
sealed class TofuDecision {
    data class FirstSeen(val fingerprint: String) : TofuDecision()
    data class Trusted(val fingerprint: String) : TofuDecision()
    data class Mismatch(val expected: String, val actual: String) : TofuDecision()
}

/** 证书信任持久化接口（默认实现为 SharedPreferences，单测可注入内存实现）。 */
interface TofuStore {
    fun get(key: String): String?
    fun put(key: String, fingerprint: String)
    fun remove(key: String)
}

class SharedPreferencesTofuStore(context: Context) : TofuStore {
    private val prefs =
        context.applicationContext.getSharedPreferences("direct_tls_tofu", Context.MODE_PRIVATE)

    override fun get(key: String): String? =
        prefs.getString(key, null)?.let { DirectTls.normalizeFingerprint(it) }

    override fun put(key: String, fingerprint: String) {
        val normalized = DirectTls.normalizeFingerprint(fingerprint) ?: return
        prefs.edit().putString(key, normalized).apply()
    }

    override fun remove(key: String) {
        prefs.edit().remove(key).apply()
    }
}

object DirectTls {
    fun sha256Hex(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    /** 规范化 SHA-256 指纹：去除冒号/空格/连字符并转小写，非 64 位十六进制返回 null。 */
    fun normalizeFingerprint(raw: String): String? {
        val cleaned = raw.trim()
            .replace(":", "")
            .replace(" ", "")
            .replace("-", "")
            .lowercase(Locale.ROOT)
        if (cleaned.length != 64) return null
        if (!cleaned.all { it in '0'..'9' || it in 'a'..'f' }) return null
        return cleaned
    }

    /** 将 64 位指纹按每行 8 字节（`AA:BB:...`）分成 4 行，便于人工逐位核对。 */
    fun formatFingerprintLines(hex: String): List<String> {
        val normalized = normalizeFingerprint(hex) ?: return emptyList()
        return normalized.uppercase(Locale.ROOT).chunked(16).map { line ->
            line.chunked(2).joinToString(":")
        }
    }

    /**
     * 首次连接/已保存指纹时比较：未保存为 FirstSeen，一致为 Trusted，不一致为 Mismatch（拒绝且不覆盖）。
     */
    fun evaluateTofu(stored: String?, actual: String): TofuDecision {
        val normalizedActual = normalizeFingerprint(actual)
            ?: throw IllegalArgumentException("服务器证书指纹格式无效")
        val normalizedStored = stored?.let { normalizeFingerprint(it) }
        return when {
            normalizedStored == null -> TofuDecision.FirstSeen(normalizedActual)
            normalizedStored == normalizedActual -> TofuDecision.Trusted(normalizedActual)
            else -> TofuDecision.Mismatch(normalizedStored, normalizedActual)
        }
    }

    /**
     * 探测直连网关的叶证书 SHA-256：仅用于首次连接展示指纹，不发送任何凭据，也不建立 WebSocket。
     * 探测用 TrustManager 只捕获证书；正式连接使用 [pinnedClient] 严格校验指纹。
     */
    fun probe(endpoint: DirectEndpoint, dns: Dns = Dns.SYSTEM, timeoutMs: Int = 6000): TlsProbeResult {
        require(endpoint.isSecure) { "仅 wss:// 需要探测证书" }
        val resolution = resolveDirectHost(endpoint, dns)
        if (resolution.addresses.isEmpty()) {
            throw UnknownHostException("未解析到地址: ${endpoint.host}")
        }
        val captured = AtomicReference<X509Certificate?>()
        val captureTrust = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {}
            override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
                val leaf = chain.firstOrNull() ?: throw CertificateException("服务器未提供证书")
                captured.set(leaf)
            }

            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }
        val context = SSLContext.getInstance("TLS")
        context.init(null, arrayOf<TrustManager>(captureTrust), SecureRandom())

        var lastError: Throwable? = null
        for (address in resolution.addresses) {
            val socket = context.socketFactory.createSocket() as SSLSocket
            try {
                socket.connect(InetSocketAddress(address, endpoint.port), timeoutMs)
                socket.soTimeout = timeoutMs
                if (!endpoint.isIpLiteral) {
                    val params = socket.sslParameters
                    params.serverNames = listOf(SNIHostName(endpoint.host))
                    socket.sslParameters = params
                }
                socket.startHandshake()
                @Suppress("DEPRECATION")
                val leaf = captured.get()
                    ?: (socket.session.peerCertificates.firstOrNull() as? X509Certificate)
                    ?: throw CertificateException("服务器未提供证书")
                return TlsProbeResult(resolution, sha256Hex(leaf.encoded))
            } catch (t: Throwable) {
                lastError = t
            } finally {
                try {
                    socket.close()
                } catch (_: Throwable) {
                }
            }
        }
        throw lastError ?: IllegalStateException("无法连接 ${endpoint.authority}")
    }

    /** 仅信任已固定 SHA-256 指纹的叶证书（不校验证书链与主机名，身份由指纹固定保证）。 */
    private class PinnedTrustManager(private val pinnedHex: String) : X509TrustManager {
        override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {
            throw CertificateException("客户端证书不受信任")
        }

        override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
            val leaf = chain.firstOrNull() ?: throw CertificateException("服务器未提供证书")
            val actual = sha256Hex(leaf.encoded)
            if (actual != pinnedHex) {
                throw CertificateException("证书指纹不匹配: 期望 $pinnedHex，实际 $actual")
            }
        }

        override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
    }

    /** 创建使用固定指纹校验的 OkHttpClient（支持自定义 Dns），用于 wss:// 信令与 WebSocket。 */
    fun pinnedClient(fingerprint: String, dns: Dns = Dns.SYSTEM): OkHttpClient {
        val pinned = normalizeFingerprint(fingerprint)
            ?: throw IllegalArgumentException("已保存的证书指纹格式无效")
        val trustManager = PinnedTrustManager(pinned)
        val context = SSLContext.getInstance("TLS")
        context.init(null, arrayOf<TrustManager>(trustManager), SecureRandom())
        return OkHttpClient.Builder()
            .dns(dns)
            .sslSocketFactory(context.socketFactory, trustManager)
            .hostnameVerifier { _, _ -> true }
            .connectTimeout(8, TimeUnit.SECONDS)
            .readTimeout(0, TimeUnit.MILLISECONDS)
            .build()
    }

    /** 把网络异常转为面向用户的简短中文原因，优先保留证书指纹不匹配信息。 */
    fun describeError(t: Throwable): String {
        var current: Throwable? = t
        var firstMessage: String? = null
        while (current != null) {
            val message = current.message?.takeIf { it.isNotBlank() }
            if (firstMessage == null && message != null) firstMessage = message
            if (message != null) {
                when (current) {
                    is UnknownHostException -> return "域名解析失败：$message"
                    is SocketTimeoutException -> return "连接超时：$message"
                    is ConnectException -> return "无法连接主机：$message"
                    is SSLException -> {
                        if (message.contains("证书指纹不匹配")) return message
                        return "TLS 握手失败：$message"
                    }
                }
            }
            current = current.cause
        }
        return firstMessage ?: t.javaClass.simpleName
    }
}
