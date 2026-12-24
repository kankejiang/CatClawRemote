package com.maozhua.remote.net

import android.content.Context
import java.util.Base64

/** 已配对主机记录（按对端 Ed25519 公钥索引）。 */
data class PairedHost(
    val pubkey: String,
    val name: String,
    val lastSas: String,
    val pairedAt: Long,
)

/** 配对记录存储抽象（默认实现为 SharedPreferences，单测可注入内存实现）。 */
interface PairingStore {
    fun find(pubkey: String): PairedHost?
    fun trust(host: PairedHost)
    fun forget(pubkey: String)
    fun list(): List<PairedHost>
}

/** 内存配对记录（单测与临时会话使用）。 */
class InMemoryPairingStore : PairingStore {
    private val items = LinkedHashMap<String, PairedHost>()

    override fun find(pubkey: String): PairedHost? = items[pubkey.trim()]

    override fun trust(host: PairedHost) {
        items[host.pubkey.trim()] = host.copy(pubkey = host.pubkey.trim())
    }

    override fun forget(pubkey: String) {
        items.remove(pubkey.trim())
    }

    override fun list(): List<PairedHost> = items.values.sortedByDescending { it.pairedAt }
}

class SharedPreferencesPairingStore(context: Context) : PairingStore {
    private val prefs =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    override fun find(pubkey: String): PairedHost? =
        prefs.getString(key(pubkey), null)?.let { decodePairedHost(pubkey.trim(), it) }

    override fun trust(host: PairedHost) {
        prefs.edit().putString(key(host.pubkey), encodePairedHost(host)).apply()
    }

    override fun forget(pubkey: String) {
        prefs.edit().remove(key(pubkey)).apply()
    }

    override fun list(): List<PairedHost> =
        prefs.all.mapNotNull { (k, v) ->
            if (!k.startsWith(KEY_PREFIX) || v !is String) return@mapNotNull null
            decodePairedHost(k.removePrefix(KEY_PREFIX), v)
        }.sortedByDescending { it.pairedAt }

    companion object {
        private const val PREFS_NAME = "device_pairings"
        private const val KEY_PREFIX = "peer:"
        private fun key(pubkey: String) = KEY_PREFIX + pubkey.trim()
    }
}

/** 配对记录值编码：`Base64(name).Base64(lastSas).pairedAt`（纯 JVM/Android 通用，无额外依赖）。 */
internal fun encodePairedHost(host: PairedHost): String {
    fun encode(value: String) = Base64.getEncoder().encodeToString(value.toByteArray(Charsets.UTF_8))
    return "${encode(host.name)}.${encode(host.lastSas)}.${host.pairedAt}"
}

internal fun decodePairedHost(pubkey: String, encoded: String): PairedHost? {
    val parts = encoded.split(".")
    if (parts.size != 3) return null
    val name = decodeField(parts[0]) ?: return null
    val sas = decodeField(parts[1]) ?: return null
    val pairedAt = parts[2].toLongOrNull() ?: return null
    if (sas.length != 6 || !sas.all { it.isDigit() }) return null
    return PairedHost(pubkey, name, sas, pairedAt)
}

private fun decodeField(text: String): String? =
    try {
        String(Base64.getDecoder().decode(text), Charsets.UTF_8)
    } catch (_: IllegalArgumentException) {
        null
    }
