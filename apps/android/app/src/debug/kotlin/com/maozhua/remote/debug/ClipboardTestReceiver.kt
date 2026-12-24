package com.maozhua.remote.debug

import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.util.Log

/**
 * 仅 debug 构建存在：供 adb 注入/读取剪贴板，端到端验证剪贴板同步。
 *
 * - `am broadcast -a com.maozhua.remote.DEBUG_SET_CLIPBOARD --es text "hello"`
 * - `am broadcast -a com.maozhua.remote.DEBUG_GET_CLIPBOARD`
 */
class ClipboardTestReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        when (intent.action) {
            ACTION_SET -> {
                val text = intent.getStringExtra("text") ?: return
                try {
                    manager.setPrimaryClip(ClipData.newPlainText("debug", text))
                    Log.i(TAG, "debug set clipboard chars=${text.length}")
                } catch (t: Throwable) {
                    Log.w(TAG, "debug set clipboard failed", t)
                }
            }
            ACTION_GET -> {
                val text = try {
                    val clip = manager.primaryClip
                    if (clip != null && clip.itemCount > 0) {
                        clip.getItemAt(0).coerceToText(context)?.toString()
                    } else {
                        null
                    }
                } catch (t: Throwable) {
                    Log.w(TAG, "debug get clipboard failed", t)
                    null
                }
                Log.i(TAG, "clipboard=$text")
            }
        }
    }

    companion object {
        private const val TAG = "MzRemoteDebug"
        const val ACTION_SET = "com.maozhua.remote.DEBUG_SET_CLIPBOARD"
        const val ACTION_GET = "com.maozhua.remote.DEBUG_GET_CLIPBOARD"
    }
}
