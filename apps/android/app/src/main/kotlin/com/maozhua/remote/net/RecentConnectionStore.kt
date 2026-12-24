package com.maozhua.remote.net

import android.content.Context
import java.util.Base64

/** 最近一次成功连接的主机信息（仅保存地址与显示名，不保存连接码）。 */
data class RecentConnection(
    val url: String,
    val name: String,
    val lastConnectedAt: Long,
)

/** 最近连接记录存储抽象（默认实现为 SharedPreferences，单测可注入内存实现）。 */
interface RecentConnectionStore {
    fun list(): List<RecentConnection>
    fun remember(connection: RecentConnection)
    fun forget(url: String)
}

class InMemoryRecentConnectionStore : RecentConnectionStore {
    private val items = mutableListOf<RecentConnection>()

    override fun list(): List<RecentConnection> =
        items.sortedByDescending { it.lastConnectedAt }

    override fun remember(connection: RecentConnection) {
        val normalized = connection.copy(
            url = connection.url.trim(),
            name = connection.name.trim().ifBlank { DEFAULT_NAME },
        )
        items.removeAll { it.url == normalized.url }
        items.add(normalized)
        while (items.size > MAX_RECENT) {
            items.remove(items.minByOrNull { it.lastConnectedAt })
        }
    }

    override fun forget(url: String) {
        items.removeAll { it.url == url.trim() }
    }

    companion object {
        const val MAX_RECENT = 8
        const val DEFAULT_NAME = "被控电脑"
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
            name = connection.name.trim().ifBlank { InMemoryRecentConnectionStore.DEFAULT_NAME },
        )
        val editor = prefs.edit()
        val all = prefs.all.mapNotNull { (key, value) ->
            if (!key.startsWith(KEY_PREFIX) || value !is String) return@mapNotNull null
            key to decodeRecentConnection(value)
        }
        // 同一主机地址只保留最新一条；旧版四段格式记录（含设备码）也在此一并迁移/清理。
        all.forEach { (key, old) ->
            if (old != null && old.url == normalized.url) editor.remove(key)
        }
        editor.putString(key(normalized.url), encodeRecentConnection(normalized))
        val remaining = all.mapNotNull { (_, old) -> old }
            .filterNot { it.url == normalized.url } + normalized
        remaining.sortedByDescending { it.lastConnectedAt }
            .drop(InMemoryRecentConnectionStore.MAX_RECENT)
            .forEach { editor.remove(key(it.url)) }
        editor.apply()
    }

    override fun forget(url: String) {
        val target = url.trim()
        val editor = prefs.edit()
        prefs.all.forEach { (key, value) ->
            if (key.startsWith(KEY_PREFIX) && value is String) {
                val old = decodeRecentConnection(value)
                if (old != null && old.url == target) editor.remove(key)
            }
        }
        editor.remove(key(target))
        editor.apply()
    }

    companion object {
        private const val PREFS_NAME = "recent_connections"
        private const val KEY_PREFIX = "recent:"
        private fun key(url: String): String {
            val encoded = Base64.getUrlEncoder().withoutPadding()
                .encodeToString(url.toByteArray(Charsets.UTF_8))
            return KEY_PREFIX + encoded
        }
    }
}

private fun encodeRecentConnection(connection: RecentConnection): String {
    fun encode(value: String) =
        Base64.getEncoder().encodeToString(value.toByteArray(Charsets.UTF_8))
    return "${encode(connection.name)}.${encode(connection.url)}.${connection.lastConnectedAt}"
}

private fun decodeRecentConnection(encoded: String): RecentConnection? {
    val parts = encoded.split(".")
    // 新格式为 name.url.timestamp；兼容旧版 name.url.code.timestamp（丢弃旧设备码字段）。
    val namePart: String
    val urlPart: String
    val timestampPart: String
    when (parts.size) {
        3 -> {
            namePart = parts[0]
            urlPart = parts[1]
            timestampPart = parts[2]
        }
        4 -> {
            namePart = parts[0]
            urlPart = parts[1]
            timestampPart = parts[3]
        }
        else -> return null
    }
    val name = decodeRecentField(namePart) ?: return null
    val url = decodeRecentField(urlPart) ?: return null
    val lastConnectedAt = timestampPart.toLongOrNull() ?: return null
    if (url.isBlank()) return null
    return RecentConnection(url, name.ifBlank { InMemoryRecentConnectionStore.DEFAULT_NAME }, lastConnectedAt)
}

private fun decodeRecentField(text: String): String? =
    try {
        String(Base64.getDecoder().decode(text), Charsets.UTF_8)
    } catch (_: IllegalArgumentException) {
        null
    }