package com.maozhua.remote.net

import android.content.Context
import java.util.Base64

/** 最近一次成功连接的主机信息（仅保存地址、设备码和显示名，不保存临时密码）。 */
data class RecentConnection(
    val url: String,
    val code: String,
    val name: String,
    val lastConnectedAt: Long,
)

/** 最近连接记录存储抽象（默认实现为 SharedPreferences，单测可注入内存实现）。 */
interface RecentConnectionStore {
    fun list(): List<RecentConnection>
    fun remember(connection: RecentConnection)
    fun forget(url: String, code: String)
}

class InMemoryRecentConnectionStore : RecentConnectionStore {
    private val items = mutableListOf<RecentConnection>()

    override fun list(): List<RecentConnection> =
        items.sortedByDescending { it.lastConnectedAt }

    override fun remember(connection: RecentConnection) {
        val normalized = connection.copy(
            url = connection.url.trim(),
            code = connection.code.trim(),
            name = connection.name.trim(),
        )
        items.removeAll { it.url == normalized.url && it.code == normalized.code }
        items.add(normalized)
        while (items.size > MAX_RECENT) {
            items.remove(items.minByOrNull { it.lastConnectedAt })
        }
    }

    override fun forget(url: String, code: String) {
        items.removeAll { it.url == url.trim() && it.code == code.trim() }
    }

    companion object {
        const val MAX_RECENT = 8
    }
}

class SharedPreferencesRecentConnectionStore(context: Context) : RecentConnectionStore {
    private val prefs =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    override fun list(): List<RecentConnection> =
        prefs.all.mapNotNull { (key, value) ->
            if (!key.startsWith(KEY_PREFIX) || value !is String) return@mapNotNull null
            decodeRecentConnection(value)
        }.sortedByDescending { it.lastConnectedAt }.take(InMemoryRecentConnectionStore.MAX_RECENT)

    override fun remember(connection: RecentConnection) {
        val normalized = connection.copy(
            url = connection.url.trim(),
            code = connection.code.trim(),
            name = connection.name.trim().ifBlank { connection.code.trim() },
        )
        val editor = prefs.edit()
        // 同一主机（地址 + 设备码）只保留最新一条。
        prefs.all.forEach { (key, value) ->
            if (key.startsWith(KEY_PREFIX) && value is String) {
                val old = decodeRecentConnection(value)
                if (old != null && old.url == normalized.url && old.code == normalized.code) {
                    editor.remove(key)
                }
            }
        }
        editor.putString(key(normalized.url, normalized.code), encodeRecentConnection(normalized))
        val remaining = prefs.all.mapNotNull { (key, value) ->
            if (!key.startsWith(KEY_PREFIX) || value !is String) return@mapNotNull null
            val old = decodeRecentConnection(value) ?: return@mapNotNull null
            if (old.url == normalized.url && old.code == normalized.code) return@mapNotNull null
            old
        } + normalized
        remaining.sortedByDescending { it.lastConnectedAt }
            .drop(InMemoryRecentConnectionStore.MAX_RECENT)
            .forEach { editor.remove(key(it.url, it.code)) }
        editor.apply()
    }

    override fun forget(url: String, code: String) {
        prefs.edit().remove(key(url.trim(), code.trim())).apply()
    }

    companion object {
        private const val PREFS_NAME = "recent_connections"
        private const val KEY_PREFIX = "recent:"
        private fun key(url: String, code: String): String {
            fun encode(value: String) =
                Base64.getUrlEncoder().withoutPadding().encodeToString(value.toByteArray(Charsets.UTF_8))
            return KEY_PREFIX + encode(url) + ":" + encode(code)
        }
    }
}

private fun encodeRecentConnection(connection: RecentConnection): String {
    fun encode(value: String) =
        Base64.getEncoder().encodeToString(value.toByteArray(Charsets.UTF_8))
    return "${encode(connection.name)}.${encode(connection.url)}.${encode(connection.code)}.${connection.lastConnectedAt}"
}

private fun decodeRecentConnection(encoded: String): RecentConnection? {
    val parts = encoded.split(".")
    if (parts.size != 4) return null
    val name = decodeRecentField(parts[0]) ?: return null
    val url = decodeRecentField(parts[1]) ?: return null
    val code = decodeRecentField(parts[2]) ?: return null
    val lastConnectedAt = parts[3].toLongOrNull() ?: return null
    if (url.isBlank() || code.isBlank()) return null
    return RecentConnection(url, code, name.ifBlank { code }, lastConnectedAt)
}

private fun decodeRecentField(text: String): String? =
    try {
        String(Base64.getDecoder().decode(text), Charsets.UTF_8)
    } catch (_: IllegalArgumentException) {
        null
    }