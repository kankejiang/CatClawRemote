package com.maozhua.remote.net

import java.io.ByteArrayOutputStream

/** 与 `crates/mz-core/src/stream.rs` 对齐的 JPEG 帧分片组装器。 */
class FrameAssembler {
    private var seq: Int = -1
    private var total: Int = 0
    private var chunks: Array<ByteArray?> = emptyArray()

    /** 输入一个二进制分片；收齐一帧时返回 `(seq, jpeg)`。 */
    fun push(data: ByteArray): Pair<Int, ByteArray>? {
        if (data.size < CHUNK_HEADER_LEN) return null
        if (data[0] != 'M'.code.toByte() || data[1] != 'Z'.code.toByte() ||
            data[2] != 1.toByte() || data[3] != 1.toByte()
        ) {
            return null
        }
        val chunkSeq = readIntBe(data, 4)
        val index = readU16Be(data, 8)
        val count = readU16Be(data, 10)
        if (count == 0 || index >= count) return null

        if (this.seq != chunkSeq) {
            this.seq = chunkSeq
            this.total = count
            this.chunks = arrayOfNulls(count)
        } else if (this.total != count) {
            return null
        }
        this.chunks[index] = data.copyOfRange(CHUNK_HEADER_LEN, data.size)
        if (this.chunks.any { it == null }) return null

        val out = ByteArrayOutputStream()
        for (chunk in this.chunks) {
            out.write(chunk ?: ByteArray(0))
        }
        val resultSeq = this.seq
        this.seq = -1
        this.total = 0
        this.chunks = emptyArray()
        return resultSeq to out.toByteArray()
    }

    private fun readU16Be(data: ByteArray, offset: Int): Int =
        ((data[offset].toInt() and 0xff) shl 8) or (data[offset + 1].toInt() and 0xff)

    private fun readIntBe(data: ByteArray, offset: Int): Int =
        ((data[offset].toInt() and 0xff) shl 24) or
            ((data[offset + 1].toInt() and 0xff) shl 16) or
            ((data[offset + 2].toInt() and 0xff) shl 8) or
            (data[offset + 3].toInt() and 0xff)

    companion object {
        const val CHUNK_HEADER_LEN = 12
    }
}

/** 把界面上的按键名映射为 X11 keysym（与 Linux/Windows 被控端协议一致）。 */
object Keysyms {
    val modifiers = mapOf(
        "Ctrl" to 0xffe3,
        "Alt" to 0xffe9,
        "Del" to 0xffff,
        "Win" to 0xffeb,
        "Tab" to 0xff09,
        "Esc" to 0xff1b,
        "Shift" to 0xffe1,
    )

    fun forVirtualKey(label: String): Int? = when (label) {
        "空格" -> 0x20
        "，", "," -> 0x2c
        "。", "." -> 0x2e
        "Backspace", "⌫" -> 0xff08
        "Enter", "↵" -> 0xff0d
        "Shift", "⇧" -> 0xffe1
        "Tab" -> 0xff09
        "Esc" -> 0xff1b
        "123", "ABC", "Fn" -> null
        else -> when {
            label.length == 1 -> label[0].code
            // F1–F12 对应 X11 keysym 0xffbe..0xffc9
            label.length in 2..3 && label[0] == 'F' -> {
                val n = label.substring(1).toIntOrNull()
                if (n != null && n in 1..12) 0xffbe + (n - 1) else modifiers[label]
            }
            else -> modifiers[label]
        }
    }
}
