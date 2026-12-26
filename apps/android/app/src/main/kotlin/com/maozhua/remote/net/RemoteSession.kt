package com.maozhua.remote.net

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.util.Log
import okhttp3.Dns
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject
import org.webrtc.DataChannel
import org.webrtc.DefaultVideoDecoderFactory
import org.webrtc.DefaultVideoEncoderFactory
import org.webrtc.EglBase
import org.webrtc.IceCandidate
import org.webrtc.MediaConstraints
import org.webrtc.MediaStream
import org.webrtc.MediaStreamTrack
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.RTCStatsCollectorCallback
import org.webrtc.RTCStatsReport
import org.webrtc.RtpReceiver
import org.webrtc.RtpTransceiver
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription
import org.webrtc.VideoTrack
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

data class RemoteMonitor(
    val index: Int,
    val name: String,
    val width: Int,
    val height: Int,
    val primary: Boolean,
)

data class RemoteWindow(
    val index: Int,
    val title: String,
    val width: Int,
    val height: Int,
)

/** 将 `connect_failed.reason` / `session_end.reason` 转为面向用户的中文提示。 */
internal fun translateConnectionFailureReason(reason: String): String = when (reason) {
    "bad_password" -> "连接码错误"
    "peer_offline" -> "被控电脑不在线"
    "password_expired" -> "临时连接码已过期"
    "temporary_code_expired" -> "临时连接码已失效（本次会话结束后不可再用），请使用永久连接码或获取新的临时连接码"
    "device_id_required" -> "该地址对应多台电脑，无法仅凭 IP 自动选择"
    "user_rejected" -> "被控电脑拒绝了连接"
    "busy" -> "被控电脑正忙"
    "rate_limited" -> "尝试过于频繁，请稍后再试"
    "fingerprint_verify_failed" -> "主机身份验签失败"
    else -> reason.ifBlank { "未知原因" }
}

/** 这类失败重试也不会成功，自动重连应立即停止并提示用户更换连接码。 */
internal fun isNonRetryableFailure(message: String): Boolean =
    message.contains("连接码错误") ||
        message.contains("临时连接码已失效") ||
        message.contains("临时连接码已过期") ||
        message.contains("被控电脑拒绝了连接")

/**
 * Android 主控端真实会话：
 * - OkHttp WebSocket 连接被控端局域网信令网关（hello → connect_request → session_started → offer/answer）；
 * - WebRTC Android SDK 建立 `control` DataChannel（host candidate 直连）；
 * - 接收 JPEG 分片帧并解码显示，发送 `frame_ack` 与鼠标/键盘输入事件。
 */
class RemoteSession(
    private val context: Context,
    private val listener: Listener,
    private val sharedEglContext: EglBase.Context? = null,
) {
    interface Listener {
        fun onStep(step: Int)
        fun onConnected(peerName: String, remoteWidth: Int, remoteHeight: Int)
        fun onFrame(bitmap: Bitmap, fps: Float, kbps: Int)
        fun onVideoTrack(track: VideoTrack)
        fun onVideoStats(fps: Float, kbps: Int)
        fun onRtt(rttMs: Int)
    fun onClipboard(text: String)

    /** 被控端剪贴板图片（JPEG 字节）。 */
    fun onClipboardImage(jpeg: ByteArray) {}
        /** 被控端在会话开始时上报的真实 Windows 光标位置（归一化 0–1），供触控板相对移动从当前位置继续。 */
        fun onCursorPosition(x: Float, y: Float, visible: Boolean) {}
        /** 被控端上报的真实光标形状；本地绘制时按热点叠加到画面上。 */
        fun onCursorShape(bitmap: Bitmap, hotX: Int, hotY: Int) {}
        fun onTerminalOpened(cols: Int, rows: Int, backend: String?) {}
        fun onTerminalOutput(text: String) {}
        fun onTerminalExit(code: Int?, error: String?) {}
        fun onFileAccepted(id: String, offset: Long) {}
        fun onFileRejected(id: String, reason: String) {}
        fun onFileResult(id: String, ok: Boolean, reason: String?) {}
        fun onRemoteSizeChanged(width: Int, height: Int) {}
        fun onMonitorList(monitors: List<RemoteMonitor>, current: Int) {}
        fun onWindowList(windows: List<RemoteWindow>, current: Int) {}
        fun onAudioTrackAvailable(available: Boolean) {}
        fun onClosed(reason: String)
        fun onError(message: String)
        /** answer 验签通过且 SAS 已计算：由 AppState 判断已配对直接继续，或弹窗等待用户确认。 */
        fun onSasReady(sasCode: String, peerName: String, peerPubkey: String) {}
    }

    private val main = Handler(Looper.getMainLooper())
    private val sendExecutor = Executors.newSingleThreadExecutor()
    private val decodeExecutor = Executors.newSingleThreadExecutor()
    private val stopped = AtomicBoolean(false)
    private val connected = AtomicBoolean(false)
    private val offerSent = AtomicBoolean(false)

    private var ws: WebSocket? = null
    private var pc: PeerConnection? = null
    private var dataChannel: DataChannel? = null
    private var remoteAudioTrack: org.webrtc.AudioTrack? = null
    private var audioMuted = false
    private var fileChannel: DataChannel? = null
    private val fileChannelOpen = AtomicBoolean(false)
    private var terminalChannel: DataChannel? = null
    private val terminalChannelOpen = AtomicBoolean(false)
    private var factory: PeerConnectionFactory? = null
    private var factoryEglBase: EglBase? = null
    private var identity: DeviceIdentity? = null
    private var peerPubkey: String = ""
    private var offerFingerprint: String? = null
    private var sessionSas: String? = null
    private val pairingLock = Any()
    private var awaitingPairing = false
    private var pendingAnswerSdp: String? = null
    private var targetCode: String = ""
    private var targetPassword: String = ""
    private var sessionId: String = ""
    private var peerName: String = ""
    private var remoteWidth: Int = 0
    private var remoteHeight: Int = 0
    @Volatile
    private var dcOpen: Boolean = false
    @Volatile
    private var lastRemoteActivityMs: Long = 0L
    @Volatile
    private var foreground: Boolean = true
    private var lastVideoFrames: Long = -1L
    private var lastVideoBytes: Long = -1L
    private var lastVideoStatsAt: Long = 0L

    private val assembler = FrameAssembler()
    private val assemblerLock = Any()
    private val statsLock = Any()
    private var statsStart = 0L
    private var statsFrames = 0
    private var statsBytes = 0L
    private var currentFps = 0f
    private var currentKbps = 0
    private val pingRunnable = object : Runnable {
        override fun run() {
            if (stopped.get() || !dcOpen) return
            val ts = System.currentTimeMillis()
            sendText(JSONObject().put("t", "ping").put("ts", ts).toString())
            main.postDelayed(this, PING_INTERVAL_MS)
        }
    }
    private val statsRunnable = object : Runnable {
        override fun run() {
            if (stopped.get() || !dcOpen) return
            val peer = pc ?: return
            peer.getStats(object : RTCStatsCollectorCallback {
                override fun onStatsDelivered(report: RTCStatsReport?) {
                    if (stopped.get() || report == null) return
                    handleVideoStats(report)
                }
            })
            main.postDelayed(this, STATS_INTERVAL_MS)
        }
    }
    private val watchdogRunnable = object : Runnable {
        override fun run() {
            if (stopped.get()) return
            if (dcOpen) {
                val now = System.currentTimeMillis()
                if (!foreground) {
                    lastRemoteActivityMs = now
                } else if (lastRemoteActivityMs > 0L && now - lastRemoteActivityMs > CONNECTION_TIMEOUT_MS) {
                    Log.w(TAG, "超过 ${CONNECTION_TIMEOUT_MS}ms 未收到远端数据，判定连接断开")
                    notifyClosed("心跳超时，连接已断开")
                    return
                }
            }
            main.postDelayed(this, WATCHDOG_INTERVAL_MS)
        }
    }

    /** 前后台切换：后台时暂停心跳超时判定，回到前台立即恢复。 */
    fun setForeground(active: Boolean) {
        foreground = active
        if (active) lastRemoteActivityMs = System.currentTimeMillis()
    }

    /** 连接被控端：只填目标 IP/域名信令地址与 6 位连接码（永久或临时），目标设备码留空由网关自动解析。 */
    fun connect(
        rawUrl: String,
        connectCode: String,
        tlsFingerprint: String? = null,
        dns: Dns = Dns.SYSTEM,
    ) {
        targetCode = ""
        targetPassword = connectCode.trim()
        val url = normalizeUrl(rawUrl)
        val deviceIdentity = try {
            DeviceIdentity.loadOrCreate(java.io.File(context.filesDir, DeviceIdentity.IDENTITY_FILE_NAME))
        } catch (t: Throwable) {
            fail("加载设备身份失败：${t.message ?: "未知错误"}")
            return
        }
        identity = deviceIdentity
        Log.i(TAG, "加载设备身份公钥: ${deviceIdentity.pubkeyBase64}")
        Log.i(TAG, "连接信令网关: $url" + if (tlsFingerprint != null) "（固定证书指纹）" else "")
        val client = if (tlsFingerprint != null) {
            try {
                DirectTls.pinnedClient(tlsFingerprint, dns)
            } catch (t: Throwable) {
                fail("证书指纹配置无效：${t.message ?: "未知错误"}")
                return
            }
        } else {
            OkHttpClient.Builder()
                .dns(dns)
                .connectTimeout(8, TimeUnit.SECONDS)
                .readTimeout(0, TimeUnit.MILLISECONDS)
                .build()
        }
        val request = Request.Builder().url(url).build()
        ws = client.newWebSocket(request, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                Log.i(TAG, "信令 WebSocket 已打开")
                if (stopped.get()) return
                notifyStep(1)
                val hello = JSONObject()
                    .put("role", "controller")
                    .put("name", "Android 手机")
                    .put("platform", "android")
                    .put("pubkey", deviceIdentity.pubkeyBase64)
                    .put("capabilities", JSONArray().put("datachannel").put("lan-win"))
                    .put("mode", "direct")
                webSocket.send(envelope("hello", hello))
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                if (stopped.get()) return
                handleSignal(text)
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (stopped.get()) return
                Log.w(TAG, "信令 WebSocket 失败", t)
                fail("信令连接失败：${DirectTls.describeError(t)}")
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                if (stopped.get()) return
                if (connected.get()) notifyClosed("信令连接已关闭") else fail("信令连接已关闭")
            }
        })
    }

    fun disconnect() {
        if (!stopped.compareAndSet(false, true)) return
        sendSessionEnd()
        cleanup()
    }

    fun sendMouseMove(x: Float, y: Float) {
        val event = JSONObject()
            .put("k", "mouse_move")
            .put("x", x.coerceIn(0f, 1f).toDouble())
            .put("y", y.coerceIn(0f, 1f).toDouble())
        sendInput(event)
    }

    fun sendMouseButton(button: Int, down: Boolean) {
        val event = JSONObject()
            .put("k", "mouse_button")
            .put("button", button)
            .put("down", down)
        sendInput(event)
    }

    fun sendWheel(dx: Double, dy: Double) {
        val event = JSONObject()
            .put("k", "wheel")
            .put("dx", dx)
            .put("dy", dy)
        sendInput(event)
    }

    /** 告知被控端由本机绘制光标：被控端将停止把光标合成进视频帧。 */
    fun sendCursorMode(local: Boolean) {
        sendText(JSONObject().put("t", "cursor_mode").put("local", local).toString())
    }

    /** 仅观看模式：true 时被控端也会拒绝输入与剪贴板写入。 */
    fun sendWatchOnly(enabled: Boolean) {
        sendText(JSONObject().put("t", "watch_only").put("enabled", enabled).toString())
    }

    fun setAudioMuted(muted: Boolean) {
        audioMuted = muted
        remoteAudioTrack?.setEnabled(!muted)
    }

    fun hasRemoteAudio(): Boolean = remoteAudioTrack != null

    fun sendSelectMonitor(index: Int) {
        sendText(JSONObject().put("t", "select_monitor").put("index", index).toString())
    }

    fun sendSelectWindow(index: Int) {
        sendText(JSONObject().put("t", "select_window").put("index", index).toString())
    }

    fun requestWindowList() {
        sendText(JSONObject().put("t", "refresh_windows").toString())
    }

    fun openTerminal(cols: Int = 100, rows: Int = 30) {
        sendText(
            JSONObject()
                .put("t", "terminal_open")
                .put("cols", cols)
                .put("rows", rows)
                .toString(),
        )
    }

    fun sendTerminalInput(data: ByteArray) {
        sendTerminalText(
            JSONObject()
                .put("t", "terminal_input")
                .put("data", Base64.encodeToString(data, Base64.NO_WRAP))
                .toString(),
        )
    }

    fun closeTerminal() {
        sendTerminalText(JSONObject().put("t", "terminal_close").toString())
    }

    fun sendFileOffer(id: String, name: String, size: Long, sha256: String) {
        sendText(
            JSONObject()
                .put("t", "file_offer")
                .put("id", id)
                .put("name", name)
                .put("size", size)
                .put("sha256", sha256)
                .toString(),
        )
    }

    /** 发送一个 64KB 文件分块；file 通道未打开或缓冲区满时返回 false。 */
    fun sendFileChunk(id: String, seq: Int, payload: ByteArray): Boolean {
        val channel = fileChannel ?: return false
        if (!fileChannelOpen.get() || payload.size > 64 * 1024) return false
        val idBytes = id.toByteArray(Charsets.UTF_8)
        if (idBytes.isEmpty() || idBytes.size > 64) return false
        val buffer = ByteBuffer.allocate(4 + idBytes.size + 4 + payload.size)
        buffer.putInt(idBytes.size)
        buffer.put(idBytes)
        buffer.putInt(seq)
        buffer.put(payload)
        buffer.flip()
        return channel.send(DataChannel.Buffer(buffer, true))
    }

    fun fileBufferedAmount(): Long = fileChannel?.bufferedAmount() ?: 0L

    fun sendFileComplete(id: String) {
        sendText(JSONObject().put("t", "file_complete").put("id", id).toString())
    }

    fun sendFileCancel(id: String) {
        sendText(JSONObject().put("t", "file_cancel").put("id", id).toString())
    }

    /**
     * 触屏模式：发送 Windows 触摸事件。
     *
     * id 为触点编号 0–9（当前仅使用 0）；phase 为 down/move/up/cancel。
     * 坐标与被控屏幕归一化为 0–1，与鼠标事件使用同一坐标系。
     */
    fun sendTouch(id: Int, phase: String, x: Float, y: Float) {
        val event = JSONObject()
            .put("k", "touch")
            .put("id", id)
            .put("phase", phase)
            .put("x", x.coerceIn(0f, 1f).toDouble())
            .put("y", y.coerceIn(0f, 1f).toDouble())
        sendInput(event)
    }

    /** 动态调整被控端串流参数（画质档位切换时调用）。 */
    fun sendConfig(fps: Int, maxWidth: Int, quality: Int) {
        val msg = JSONObject()
            .put("t", "config")
            .put("fps", fps)
            .put("max_width", maxWidth)
            .put("quality", quality)
        sendText(msg.toString())
    }

    /** 发送剪贴板纯文本到被控端。 */
    fun sendClipboard(text: String) {
        if (text.isEmpty()) return
        val msg = JSONObject()
            .put("t", "clipboard")
            .put("text", text)
        sendText(msg.toString())
    }

    fun sendClipboardImage(jpeg: ByteArray, width: Int, height: Int) {
        if (jpeg.isEmpty()) return
        val msg = JSONObject()
            .put("t", "clipboard_image")
            .put("format", "jpeg")
            .put("width", width)
            .put("height", height)
            .put("data", Base64.encodeToString(jpeg, Base64.NO_WRAP))
        sendText(msg.toString())
    }

    fun sendKey(keysym: Int, down: Boolean) {
        val event = JSONObject()
            .put("k", "key")
            .put("keysym", keysym)
            .put("down", down)
        sendInput(event)
    }

    private fun handleSignal(text: String) {
        val envelope = try {
            JSONObject(text)
        } catch (t: Throwable) {
            Log.w(TAG, "无法解析信令 JSON", t)
            return
        }
        val type = envelope.optString("type")
        val payload = envelope.optJSONObject("payload") ?: JSONObject()
        Log.i(TAG, "收到信令: $type")
        when (type) {
            "hello_ack" -> {
                notifyStep(2)
                val controller = JSONObject()
                    .put("name", "Android 手机")
                    .put("platform", "android")
                    .put("pubkey", identity?.pubkeyBase64 ?: "")
                val req = JSONObject()
                    .put("target_device_id", targetCode)
                    .put("password", targetPassword)
                    .put("controller", controller)
                ws?.send(envelope("connect_request", req))
            }
            "connect_failed" -> fail("连接失败：${translateConnectionFailureReason(payload.optString("reason"))}")
            "error" -> fail("信令错误：${payload.optString("message", payload.optString("code"))}")
            "session_started" -> {
                sessionId = payload.optString("session_id")
                val peer = payload.optJSONObject("peer")
                peerName = peer?.optString("name")?.takeIf { it.isNotBlank() } ?: ""
                peerPubkey = peer?.optString("pubkey") ?: ""
                notifyStep(3)
                createPeerAndOffer()
            }
            "answer" -> {
                if (payload.optString("session_id") != sessionId) {
                    fail("answer 的 session_id 不匹配")
                    return
                }
                val sdpJson = payload.optString("sdp")
                val fingerprintSig = payload.optString("fingerprint_sig")
                val verifiedFp = DeviceIdentity.verifySdpFingerprint(
                    peerPubkey,
                    sessionId,
                    "answer",
                    sdpJson,
                    fingerprintSig,
                )
                if (verifiedFp == null) {
                    Log.w(TAG, "主机 answer DTLS 指纹验签失败 peer=$peerPubkey")
                    sendSessionEnd("fingerprint_verify_failed")
                    fail("主机身份验签失败：DTLS 指纹签名无效")
                    return
                }
                Log.i(TAG, "主机 answer DTLS 指纹验签通过 fp=$verifiedFp")
                val sas = computeSas(verifiedFp)
                if (sas == null) {
                    fail("无法计算 SAS 确认码")
                    return
                }
                synchronized(pairingLock) {
                    pendingAnswerSdp = sdpJson
                    awaitingPairing = true
                }
                Log.i(TAG, "等待配对确认: peer=$peerName sas=$sas")
                main.post {
                    if (!stopped.get()) listener.onSasReady(sas, peerName, peerPubkey)
                }
            }
            "session_end" -> {
                if (connected.get()) notifyClosed("对端已结束会话")
                else fail("连接已取消：${payload.optString("reason")}")
            }
        }
    }

    private fun createPeerAndOffer() {
        val peerFactory = ensureFactory()
        val config = PeerConnection.RTCConfiguration(emptyList()).apply {
            sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
            continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_ONCE
            iceCandidatePoolSize = 0
        }
        val peer = peerFactory.createPeerConnection(config, peerObserver)
        if (peer == null) {
            fail("创建 WebRTC PeerConnection 失败")
            return
        }
        pc = peer
        // 先声明只接收视频的 transceiver，offer 中携带 m=video，被控端可协商 H.264 发送轨。
        peer.addTransceiver(
            MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO,
            RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.RECV_ONLY),
        )
        Log.i(TAG, "已添加 recvonly 视频 transceiver（等待 H.264 视频轨）")
        peer.addTransceiver(
            MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO,
            RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.RECV_ONLY),
        )
        Log.i(TAG, "已添加 recvonly 音频 transceiver（等待系统音频轨）")
        val init = DataChannel.Init().apply {
            ordered = true
            protocol = ""
        }
        val channel = peer.createDataChannel("control", init)
        if (channel == null) {
            fail("创建 control DataChannel 失败")
            return
        }
        dataChannel = channel
        dcOpen = false
        channel.registerObserver(object : DataChannel.Observer {
            override fun onBufferedAmountChange(previousAmount: Long) {}

            override fun onStateChange() {
                val state = channel.state()
                Log.i(TAG, "DataChannel 状态变化: $state")
                when (state) {
                    DataChannel.State.OPEN -> {
                        dcOpen = true
                        lastRemoteActivityMs = System.currentTimeMillis()
                        notifyStep(4)
                        startPingLoop()
                        main.removeCallbacks(statsRunnable)
                        main.postDelayed(statsRunnable, STATS_INTERVAL_MS)
                        main.removeCallbacks(watchdogRunnable)
                        main.postDelayed(watchdogRunnable, WATCHDOG_INTERVAL_MS)
                    }
                    DataChannel.State.CLOSED -> {
                        if (connected.get()) notifyClosed("DataChannel 已关闭")
                    }
                    else -> {}
                }
            }

            override fun onMessage(buffer: DataChannel.Buffer?) {
                if (buffer == null) return
                lastRemoteActivityMs = System.currentTimeMillis()
                val bytes = ByteArray(buffer.data.remaining())
                buffer.data.get(bytes)
                if (buffer.binary) {
                    handleBinary(bytes)
                } else {
                    handleControlText(String(bytes, Charsets.UTF_8))
                }
            }
        })

        // 文件传输通道：与 control 分开，承载 64KB 二进制分块。
        val fileInit = DataChannel.Init().apply {
            ordered = true
            protocol = ""
        }
        peer.createDataChannel("file", fileInit)?.let { file ->
            fileChannel = file
            file.registerObserver(object : DataChannel.Observer {
                override fun onBufferedAmountChange(previousAmount: Long) {}

                override fun onStateChange() {
                    val open = file.state() == DataChannel.State.OPEN
                    fileChannelOpen.set(open)
                    Log.i(TAG, "文件 DataChannel 状态: ${file.state()}")
                }

                override fun onMessage(buffer: DataChannel.Buffer?) {
                    // 接收端当前只上传文件；file 通道上的回复走 control。
                }
            })
        } ?: Log.w(TAG, "创建 file DataChannel 失败，文件上传禁用")

        // 终端输出通道：与 control 分开，避免大段日志/编译输出阻塞输入和心跳。
        val terminalInit = DataChannel.Init().apply {
            ordered = true
            protocol = ""
        }
        peer.createDataChannel("terminal", terminalInit)?.let { terminal ->
            terminalChannel = terminal
            terminal.registerObserver(object : DataChannel.Observer {
                override fun onBufferedAmountChange(previousAmount: Long) {}

                override fun onStateChange() {
                    val open = terminal.state() == DataChannel.State.OPEN
                    terminalChannelOpen.set(open)
                    Log.i(TAG, "终端 DataChannel 状态: ${terminal.state()}")
                }

                override fun onMessage(buffer: DataChannel.Buffer?) {
                    if (buffer == null || buffer.binary) return
                    lastRemoteActivityMs = System.currentTimeMillis()
                    val bytes = ByteArray(buffer.data.remaining())
                    buffer.data.get(bytes)
                    handleControlText(String(bytes, Charsets.UTF_8))
                }
            })
        } ?: Log.w(TAG, "创建 terminal DataChannel 失败，终端输出回退 control")

        // Unified Plan 下由显式 recvonly 视频 transceiver 生成 m=video，不再使用旧版约束开关。
        val constraints = MediaConstraints()
        peer.createOffer(object : SdpObserver {
            override fun onCreateSuccess(desc: SessionDescription?) {
                if (desc == null) {
                    fail("创建 SDP Offer 失败")
                    return
                }
                peer.setLocalDescription(object : SdpObserver {
                    override fun onSetSuccess() {
                        // 等待 ICE 收集完成后发送非 trickle offer；同时挂一个兜底定时器。
                        main.postDelayed({
                            if (!offerSent.get() && !stopped.get()) sendOffer()
                        }, 1800)
                    }
                    override fun onSetFailure(error: String?) {
                        fail("设置本地 SDP 失败：$error")
                    }
                    override fun onCreateSuccess(desc: SessionDescription?) {}
                    override fun onCreateFailure(error: String?) {}
                }, desc)
            }
            override fun onCreateFailure(error: String?) {
                fail("创建 SDP Offer 失败：$error")
            }
            override fun onSetSuccess() {}
            override fun onSetFailure(error: String?) {}
        }, constraints)
    }

    private fun sendOffer() {
        val local = pc?.localDescription ?: return
        val deviceIdentity = identity ?: return
        if (!offerSent.compareAndSet(false, true)) return
        val fingerprintSig = try {
            offerFingerprint = DeviceIdentity.extractDtlsFingerprint(local.description)
            deviceIdentity.signSdpFingerprint(sessionId, "offer", local.description)
        } catch (t: Throwable) {
            Log.w(TAG, "签名 offer DTLS 指纹失败", t)
            fail("签名 DTLS 指纹失败：${t.message ?: "未知错误"}")
            return
        }
        val sdpJson = JSONObject()
            .put("type", "offer")
            .put("sdp", local.description)
            .toString()
        val payload = JSONObject()
            .put("session_id", sessionId)
            .put("sdp", sdpJson)
            .put("fingerprint_sig", fingerprintSig)
        Log.i(TAG, "发送 offer（SDP ${local.description.length} 字符，已签名 DTLS 指纹）")
        ws?.send(envelope("offer", payload))
    }

    /** 计算并记录 6 位 SAS 确认码（T6.2 首次配对确认使用）。 */
    private fun computeSas(answerFingerprint: String): String? {
        val deviceIdentity = identity ?: return null
        val offerFp = offerFingerprint ?: return null
        val sas = DeviceIdentity.sasCode(
            deviceIdentity.pubkeyBase64,
            peerPubkey,
            offerFp,
            answerFingerprint,
        )
        if (sas != null) {
            sessionSas = sas
            Log.i(TAG, "SAS 确认码: $sas")
        }
        return sas
    }

    /**
     * 配对确认结果：`trusted = true` 时继续设置远端 answer 进入 WebRTC 建连；
     * `trusted = false` 时发送 `session_end{reason:"user_rejected"}` 并终止会话。
     */
    fun resolvePairing(trusted: Boolean) {
        if (stopped.get()) return
        val sdp = synchronized(pairingLock) {
            if (!awaitingPairing) return
            awaitingPairing = false
            val pending = pendingAnswerSdp
            pendingAnswerSdp = null
            pending
        }
        if (!trusted) {
            Log.i(TAG, "用户未信任对端设备，取消配对会话")
            sendSessionEnd("user_rejected")
            fail("已取消：未信任此设备")
            return
        }
        if (sdp == null) {
            fail("缺少待处理的 answer SDP")
            return
        }
        applyRemoteAnswer(sdp)
    }

    private fun applyRemoteAnswer(sdpJson: String) {
        val inner = try {
            JSONObject(sdpJson)
        } catch (t: Throwable) {
            fail("解析 answer 失败：${t.message ?: "未知错误"}")
            return
        }
        val sdp = inner.optString("sdp")
        val peer = pc ?: return
        Log.i(TAG, "收到 answer，设置远端 SDP")
        peer.setRemoteDescription(object : SdpObserver {
            override fun onSetSuccess() {
                Log.i(TAG, "远端 answer 设置完成，等待 DataChannel 打开")
                notifyStep(4)
            }

            override fun onSetFailure(error: String?) {
                fail("设置远端 SDP 失败：$error")
            }

            override fun onCreateSuccess(desc: SessionDescription?) {}
            override fun onCreateFailure(error: String?) {}
        }, SessionDescription(SessionDescription.Type.ANSWER, sdp))
    }

    private val peerObserver = object : PeerConnection.Observer {
        override fun onSignalingChange(state: PeerConnection.SignalingState?) {}
        override fun onIceConnectionChange(state: PeerConnection.IceConnectionState?) {
            Log.i(TAG, "ICE 状态: $state")
            when (state) {
                PeerConnection.IceConnectionState.FAILED -> {
                    if (connected.get()) notifyClosed("WebRTC ICE 连接失败") else fail("WebRTC ICE 连接失败")
                }
                else -> {}
            }
        }

        override fun onIceConnectionReceivingChange(receiving: Boolean) {}
        override fun onIceGatheringChange(state: PeerConnection.IceGatheringState?) {
            Log.i(TAG, "ICE 收集状态: $state")
            if (state == PeerConnection.IceGatheringState.COMPLETE) sendOffer()
        }

        override fun onIceCandidate(candidate: IceCandidate?) {}
        override fun onIceCandidatesRemoved(candidates: Array<IceCandidate>?) {}
        override fun onAddStream(stream: MediaStream?) {}
        override fun onRemoveStream(stream: MediaStream?) {}
        override fun onDataChannel(channel: DataChannel?) {}
        override fun onRenegotiationNeeded() {}
        override fun onAddTrack(receiver: RtpReceiver?, streams: Array<MediaStream>?) {}
        override fun onTrack(transceiver: RtpTransceiver?) {
            val track = transceiver?.receiver?.track()
            Log.i(TAG, "收到远端媒体轨: ${track?.kind()} ${track?.id()}")
            if (track is VideoTrack) {
                main.post {
                    if (!stopped.get()) listener.onVideoTrack(track)
                }
            } else if (track is org.webrtc.AudioTrack) {
                remoteAudioTrack = track
                track.setEnabled(!audioMuted)
                main.post {
                    if (!stopped.get()) listener.onAudioTrackAvailable(true)
                }
            }
        }
        override fun onConnectionChange(newState: PeerConnection.PeerConnectionState?) {
            Log.i(TAG, "PeerConnection 状态: $newState")
            when (newState) {
                PeerConnection.PeerConnectionState.FAILED ->
                    if (connected.get()) notifyClosed("WebRTC 连接失败") else fail("WebRTC 连接失败")
                PeerConnection.PeerConnectionState.CLOSED ->
                    if (connected.get() && !stopped.get()) notifyClosed("WebRTC 连接已关闭")
                else -> {}
            }
        }
    }

    private fun handleControlText(text: String) {
        val json = try {
            JSONObject(text)
        } catch (t: Throwable) {
            return
        }
        when (json.optString("t")) {
            "hello" -> {
                remoteWidth = json.optInt("width")
                remoteHeight = json.optInt("height")
                Log.i(TAG, "远端屏幕尺寸: ${remoteWidth}x${remoteHeight}")
                if (connected.compareAndSet(false, true)) {
                    main.post {
                        if (!stopped.get()) listener.onConnected(peerName, remoteWidth, remoteHeight)
                    }
                } else {
                    main.post {
                        if (!stopped.get()) {
                            listener.onRemoteSizeChanged(remoteWidth, remoteHeight)
                        }
                    }
                }
            }
            "frame" -> {
                val seq = json.optInt("seq")
                val expected = json.optInt("chunks")
                Log.d(TAG, "即将接收帧 seq=$seq chunks=$expected")
            }
            "pong" -> {
                val ts = json.optLong("ts")
                if (ts > 0L) {
                    val rtt = (System.currentTimeMillis() - ts).coerceAtLeast(0L).toInt()
                    main.post {
                        if (!stopped.get()) listener.onRtt(rtt)
                    }
                }
            }
            "clipboard" -> {
                val text = json.optString("text")
                if (text.isNotEmpty()) {
                    main.post {
                        if (!stopped.get() && connected.get()) listener.onClipboard(text)
                    }
                }
            }
            "clipboard_image" -> {
                if (!json.optString("format").equals("jpeg", ignoreCase = true)) return
                val bytes = runCatching {
                    Base64.decode(json.optString("data"), Base64.DEFAULT)
                }.getOrNull()
                if (bytes != null && bytes.isNotEmpty()) {
                    main.post {
                        if (!stopped.get() && connected.get()) listener.onClipboardImage(bytes)
                    }
                }
            }
            "cursor" -> {
                val x = json.optDouble("x", Double.NaN).toFloat()
                val y = json.optDouble("y", Double.NaN).toFloat()
                val visible = json.optBoolean("visible", true)
                if (x.isFinite() && y.isFinite()) {
                    main.post {
                        if (!stopped.get() && connected.get()) {
                            listener.onCursorPosition(
                                x.coerceIn(0f, 1f),
                                y.coerceIn(0f, 1f),
                                visible,
                            )
                        }
                    }
                }
            }
            "cursor_shape" -> {
                val width = json.optInt("width")
                val height = json.optInt("height")
                val hotX = json.optInt("hot_x")
                val hotY = json.optInt("hot_y")
                val raw = json.optString("rgba")
                if (width in 1..256 && height in 1..256 && raw.isNotEmpty()) {
                    val bitmap = runCatching {
                        val rgba = Base64.decode(raw, Base64.DEFAULT)
                        if (rgba.size < width * height * 4) return@runCatching null
                        val pixels = IntArray(width * height)
                        for (i in pixels.indices) {
                            val o = i * 4
                            pixels[i] =
                                ((rgba[o + 3].toInt() and 0xff) shl 24) or
                                    ((rgba[o].toInt() and 0xff) shl 16) or
                                    ((rgba[o + 1].toInt() and 0xff) shl 8) or
                                    (rgba[o + 2].toInt() and 0xff)
                        }
                        Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
                    }.getOrNull()
                    if (bitmap != null) {
                        main.post {
                            if (!stopped.get() && connected.get()) {
                                listener.onCursorShape(bitmap, hotX, hotY)
                            }
                        }
                    }
                }
            }
            "terminal_opened" -> {
                val cols = json.optInt("cols")
                val rows = json.optInt("rows")
                val backend = json.optString("backend").takeIf { it.isNotEmpty() && it != "null" }
                main.post {
                    if (!stopped.get() && connected.get()) {
                        listener.onTerminalOpened(cols, rows, backend)
                    }
                }
            }
            "terminal_output" -> {
                val raw = json.optString("data")
                if (raw.isNotEmpty()) {
                    val text = runCatching {
                        String(Base64.decode(raw, Base64.DEFAULT), StandardCharsets.UTF_8)
                    }.getOrNull()
                    if (!text.isNullOrEmpty()) {
                        main.post {
                            if (!stopped.get() && connected.get()) listener.onTerminalOutput(text)
                        }
                    }
                }
            }
            "terminal_exit" -> {
                val code = if (json.has("code") && !json.isNull("code")) json.optInt("code") else null
                val error = if (json.isNull("error")) {
                    null
                } else {
                    json.optString("error").takeIf { it.isNotEmpty() && it != "null" }
                }
                main.post {
                    if (!stopped.get() && connected.get()) listener.onTerminalExit(code, error)
                }
            }
            "file_accept" -> {
                val id = json.optString("id")
                val offset = json.optLong("offset", 0L)
                main.post {
                    if (!stopped.get() && connected.get()) listener.onFileAccepted(id, offset)
                }
            }
            "file_reject" -> {
                val id = json.optString("id")
                val reason = json.optString("reason")
                main.post {
                    if (!stopped.get() && connected.get()) listener.onFileRejected(id, reason)
                }
            }
            "file_result" -> {
                val id = json.optString("id")
                val ok = json.optBoolean("ok")
                val reason = json.optString("reason").takeIf { it.isNotEmpty() && it != "null" }
                main.post {
                    if (!stopped.get() && connected.get()) listener.onFileResult(id, ok, reason)
                }
            }
            "monitor_list" -> {
                val array = json.optJSONArray("monitors")
                val monitors = buildList {
                    if (array != null) {
                        for (i in 0 until array.length()) {
                            val item = array.optJSONObject(i) ?: continue
                            add(
                                RemoteMonitor(
                                    index = item.optInt("index"),
                                    name = item.optString("name"),
                                    width = item.optInt("width"),
                                    height = item.optInt("height"),
                                    primary = item.optBoolean("primary"),
                                ),
                            )
                        }
                    }
                }
                val current = json.optInt("current")
                main.post {
                    if (!stopped.get() && connected.get()) {
                        listener.onMonitorList(monitors, current)
                    }
                }
            }
            "window_list" -> {
                val array = json.optJSONArray("windows")
                val windows = buildList {
                    if (array != null) {
                        for (i in 0 until array.length()) {
                            val item = array.optJSONObject(i) ?: continue
                            add(
                                RemoteWindow(
                                    index = item.optInt("index"),
                                    title = item.optString("title"),
                                    width = item.optInt("width"),
                                    height = item.optInt("height"),
                                ),
                            )
                        }
                    }
                }
                val current = json.optInt("current", -1)
                main.post {
                    if (!stopped.get() && connected.get()) {
                        listener.onWindowList(windows, current)
                    }
                }
            }
        }
    }

    private fun handleBinary(bytes: ByteArray) {
        val frame = synchronized(assemblerLock) { assembler.push(bytes) } ?: return
        val (seq, jpeg) = frame
        val (fpsSnapshot, kbpsSnapshot) = updateStats(jpeg.size)
        decodeExecutor.execute {
            if (stopped.get()) return@execute
            val bitmap = try {
                BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size)
            } catch (t: Throwable) {
                Log.w(TAG, "JPEG 解码失败", t)
                null
            }
            if (bitmap != null) {
                main.post {
                    if (!stopped.get()) listener.onFrame(bitmap, fpsSnapshot, kbpsSnapshot)
                }
            }
            // 无论解码是否成功都确认，避免被控端背压卡住。
            sendText(JSONObject().put("t", "frame_ack").put("seq", seq).toString())
        }
    }

    /** 每秒统计一次接收帧率与码率（kbps）。 */
    private fun updateStats(frameBytes: Int): Pair<Float, Int> = synchronized(statsLock) {
        val now = System.currentTimeMillis()
        if (statsStart == 0L) {
            statsStart = now
            statsFrames = 0
            statsBytes = 0L
        }
        statsFrames += 1
        statsBytes += frameBytes
        val elapsed = now - statsStart
        if (elapsed >= 1000) {
            currentFps = statsFrames * 1000f / elapsed
            currentKbps = (statsBytes * 8 / elapsed).toInt()
            statsStart = now
            statsFrames = 0
            statsBytes = 0L
        }
        currentFps to currentKbps
    }

    private fun startPingLoop() {
        main.removeCallbacks(pingRunnable)
        main.postDelayed(pingRunnable, PING_INTERVAL_MS)
    }

    /** 从 WebRTC 入站视频统计计算帧率与码率（H.264 视频轨模式下的 HUD 数据）。 */
    private fun handleVideoStats(report: RTCStatsReport) {
        var frames: Long? = null
        var bytes: Long? = null
        for (stats in report.statsMap.values) {
            if (stats.type != "inbound-rtp") continue
            val members = stats.members
            val kind = (members["kind"] ?: members["mediaType"])?.toString()
            if (kind != "video") continue
            (members["framesReceived"] as? Number)?.let { frames = it.toLong() }
            (members["bytesReceived"] as? Number)?.let { bytes = it.toLong() }
        }
        val framesNow = frames ?: return
        val bytesNow = bytes ?: return
        val now = System.currentTimeMillis()
        val prevAt = lastVideoStatsAt
        val prevFrames = lastVideoFrames
        val prevBytes = lastVideoBytes
        lastVideoStatsAt = now
        lastVideoFrames = framesNow
        lastVideoBytes = bytesNow
        if (prevAt > 0L && now > prevAt && framesNow >= prevFrames && bytesNow >= prevBytes) {
            val elapsed = now - prevAt
            val fps = (framesNow - prevFrames) * 1000f / elapsed
            val kbps = ((bytesNow - prevBytes) * 8L / elapsed).toInt()
            if (fps > 0f || kbps > 0) {
                main.post {
                    if (!stopped.get()) listener.onVideoStats(fps, kbps)
                }
            }
        }
    }

    private fun sendInput(event: JSONObject) {
        val msg = JSONObject().put("t", "input").put("event", event).toString()
        sendText(msg)
    }

    private fun sendText(text: String) {
        if (stopped.get() || !dcOpen) return
        sendExecutor.execute {
            val channel = dataChannel ?: return@execute
            try {
                val buffer = DataChannel.Buffer(ByteBuffer.wrap(text.toByteArray(Charsets.UTF_8)), false)
                channel.send(buffer)
            } catch (t: Throwable) {
                Log.w(TAG, "DataChannel 发送失败", t)
            }
        }
    }

    /** 终端输入/关闭优先走独立 terminal 通道，未打开时回退 control。 */
    private fun sendTerminalText(text: String) {
        if (stopped.get() || !dcOpen) return
        val channel = if (terminalChannelOpen.get()) terminalChannel else dataChannel
        if (channel == null) return
        sendExecutor.execute {
            try {
                val buffer = DataChannel.Buffer(
                    ByteBuffer.wrap(text.toByteArray(Charsets.UTF_8)),
                    false,
                )
                channel.send(buffer)
            } catch (t: Throwable) {
                Log.w(TAG, "terminal DataChannel 发送失败", t)
            }
        }
    }

    private fun envelope(type: String, payload: JSONObject): String {
        val env = JSONObject()
            .put("v", "0.1")
            .put("type", type)
            .put("id", UUID.randomUUID().toString())
            .put("ts", System.currentTimeMillis())
            .put("payload", payload)
        return env.toString()
    }

    private fun sendSessionEnd(reason: String = "controller_closed") {
        val sid = sessionId
        if (sid.isBlank()) return
        try {
            val payload = JSONObject().put("session_id", sid).put("reason", reason)
            ws?.send(envelope("session_end", payload))
        } catch (_: Throwable) {
        }
    }

    private fun notifyStep(step: Int) {
        main.post { if (!stopped.get()) listener.onStep(step) }
    }

    private fun fail(message: String) {
        if (!stopped.compareAndSet(false, true)) return
        cleanup()
        main.post { listener.onError(message) }
    }

    private fun notifyClosed(reason: String) {
        if (!stopped.compareAndSet(false, true)) return
        cleanup()
        main.post { listener.onClosed(reason) }
    }

    private fun cleanup() {
        dcOpen = false
        synchronized(pairingLock) {
            awaitingPairing = false
            pendingAnswerSdp = null
        }
        main.removeCallbacks(pingRunnable)
        main.removeCallbacks(statsRunnable)
        main.removeCallbacks(watchdogRunnable)
        try {
            dataChannel?.unregisterObserver()
            dataChannel?.close()
            dataChannel?.dispose()
        } catch (_: Throwable) {
        }
        dataChannel = null
        remoteAudioTrack = null
        fileChannelOpen.set(false)
        try {
            fileChannel?.unregisterObserver()
            fileChannel?.close()
            fileChannel?.dispose()
        } catch (_: Throwable) {
        }
        fileChannel = null
        terminalChannelOpen.set(false)
        try {
            terminalChannel?.unregisterObserver()
            terminalChannel?.close()
            terminalChannel?.dispose()
        } catch (_: Throwable) {
        }
        terminalChannel = null
        try {
            pc?.close()
            pc?.dispose()
        } catch (_: Throwable) {
        }
        pc = null
        try {
            ws?.close(1000, "bye")
        } catch (_: Throwable) {
        }
        ws = null
        try {
            factory?.dispose()
        } catch (_: Throwable) {
        }
        factory = null
        try {
            factoryEglBase?.release()
        } catch (_: Throwable) {
        }
        factoryEglBase = null
        sendExecutor.shutdown()
        decodeExecutor.shutdown()
    }

    private fun ensureFactory(): PeerConnectionFactory {
        factory?.let { return it }
        if (!factoryInitialized) {
            PeerConnectionFactory.initialize(
                PeerConnectionFactory.InitializationOptions.builder(context.applicationContext)
                    .setEnableInternalTracer(false)
                    .createInitializationOptions(),
            )
            factoryInitialized = true
        }
        // 必须显式注入视频编解码工厂，offer 才会携带 H.264 等视频编解码器（默认工厂为空）。
        // 解码工厂与 SurfaceViewRenderer 需要共享同一 EGL 上下文（纹理共享组），否则画面为黑屏。
        val eglContext = sharedEglContext ?: run {
            val createdEgl = EglBase.create()
            factoryEglBase = createdEgl
            createdEgl.eglBaseContext
        }
        val decoderFactory = DefaultVideoDecoderFactory(eglContext)
        Log.i(
            TAG,
            "WebRTC 视频解码器: " + decoderFactory.supportedCodecs.joinToString { it.name },
        )
        val encoderFactory = DefaultVideoEncoderFactory(eglContext, true, true)
        val created = PeerConnectionFactory.builder()
            .setVideoEncoderFactory(encoderFactory)
            .setVideoDecoderFactory(decoderFactory)
            .createPeerConnectionFactory()
        factory = created
        return created
    }

    private fun normalizeUrl(raw: String): String {
        var url = raw.trim()
        if (url.isEmpty()) return url
        if (!url.startsWith("ws://") && !url.startsWith("wss://")) {
            url = "ws://$url"
        }
        val schemeEnd = url.indexOf("://") + 3
        val slash = url.indexOf('/', schemeEnd)
        return when {
            slash < 0 -> "$url/ws"
            slash == url.length - 1 -> "${url}ws"
            else -> url
        }
    }

    companion object {
        private const val TAG = "MzRemote"
        private const val PING_INTERVAL_MS = 1000L
        private const val WATCHDOG_INTERVAL_MS = 1000L
        private const val CONNECTION_TIMEOUT_MS = 5000L
        private const val STATS_INTERVAL_MS = 1000L
        @Volatile
        private var factoryInitialized = false
    }
}
