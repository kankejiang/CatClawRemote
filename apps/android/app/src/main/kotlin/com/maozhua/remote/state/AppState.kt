package com.maozhua.remote.state

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import com.maozhua.remote.net.DirectEndpoint
import com.maozhua.remote.net.DirectTls
import com.maozhua.remote.net.DnsResolution
import com.maozhua.remote.net.Keysyms
import com.maozhua.remote.net.PairedHost
import com.maozhua.remote.net.PairingStore
import com.maozhua.remote.net.RecentConnection
import com.maozhua.remote.net.RecentConnectionStore
import com.maozhua.remote.net.RemoteSession
import com.maozhua.remote.net.RemoteMonitor
import com.maozhua.remote.net.RemoteWindow
import com.maozhua.remote.SessionKeepAliveService
import com.maozhua.remote.net.SharedPreferencesPairingStore
import com.maozhua.remote.net.SharedPreferencesRecentConnectionStore
import com.maozhua.remote.net.SharedPreferencesTofuStore
import com.maozhua.remote.net.TofuDecision
import com.maozhua.remote.net.TofuStore
import com.maozhua.remote.net.isNonRetryableFailure
import okhttp3.Dns
import org.webrtc.EglBase
import org.webrtc.VideoTrack
import java.security.MessageDigest
import java.util.UUID
import java.io.File
import java.io.InputStream
import java.io.ByteArrayOutputStream

/** Android 端主控页面。 */
enum class MzScreen { Home, Devices, Settings, Connecting, Session }

/** 远程会话输入模式。 */
enum class InputMode(val label: String) {
    /** 鼠标模式：触控手势映射为 Windows 鼠标点击/拖拽/右键/滚轮。 */
    Mouse("鼠标"),

    /** 触屏模式：单指直接以 Windows 触摸事件（InjectTouchInput）注入。 */
    Touch("触屏"),
}

data class ToastMsg(val id: Long, val text: String)

/** 画质档位对应的被控端串流参数。 */
data class StreamPreset(
    val key: String,
    val label: String,
    val width: Int,
    val jpegQuality: Int,
    val fps: Int,
)

fun streamPreset(key: String): StreamPreset = when (key) {
    // 被控端以 2560×1080 为例：此前“自动”只有 1280 宽（半分辨率），手机上放大后发糊。
    // 现在自动/高清分别给出 1600/2560 宽，流畅档保留低带宽回退；HUD 可实时切换。
    "hd" -> StreamPreset("hd", "高清", width = 2560, jpegQuality = 92, fps = 15)
    "smooth" -> StreamPreset("smooth", "流畅", width = 1280, jpegQuality = 65, fps = 10)
    else -> StreamPreset("auto", "自动", width = 1600, jpegQuality = 80, fps = 12)
}

/** 直连 WSS 首次连接 / 指纹变化时展示的证书确认弹层状态。 */
sealed class DirectCertDialog {
    abstract val endpoint: DirectEndpoint
    abstract val resolution: DnsResolution
    abstract val actualFingerprint: String

    data class Confirm(
        override val endpoint: DirectEndpoint,
        override val resolution: DnsResolution,
        override val actualFingerprint: String,
        val code: String,
    ) : DirectCertDialog()

    data class Mismatch(
        override val endpoint: DirectEndpoint,
        override val resolution: DnsResolution,
        override val actualFingerprint: String,
        val expectedFingerprint: String,
    ) : DirectCertDialog()
}

/** 首次配对时展示的 6 位 SAS 确认弹层状态。 */
data class PairingDialog(
    val sasCode: String,
    val peerName: String,
    val peerPubkey: String,
) {
    val formattedSas: String
        get() = if (sasCode.length == 6) "${sasCode.substring(0, 3)} ${sasCode.substring(3)}" else sasCode
}

/** 一次真实连接所需的参数（重连复用同一组参数与已固定证书指纹）。 */
private data class ConnectParams(
    val url: String,
    val code: String,
    val tlsFingerprint: String?,
)

/**
 * Android 端界面状态。
 *
 * 首页「连接电脑」走真实链路：OkHttp 信令 → WebRTC DataChannel → 接收被控端
 * JPEG/H.264 画面并发送鼠标/键盘输入。最近连接与已配对主机均保存在本机，
 * 不包含任何演示数据。
 *
 * `wss://` 直连模式先解析 A/AAAA 并探测服务器证书指纹：首次连接弹出确认，用户信任后
 * 按 `host:port` 持久化（TOFU）；后续连接静默固定校验，指纹变化直接拒绝。
 */
class AppState(
    private val appContext: Context? = null,
    private val dns: Dns = Dns.SYSTEM,
    private val tofuStoreOverride: TofuStore? = null,
    private val pairingStoreOverride: PairingStore? = null,
    private val recentStoreOverride: RecentConnectionStore? = null,
) {
    var screen by mutableStateOf(MzScreen.Home)

    // 连接页输入：IP/域名 + 6 位连接码（永久或临时）；连接码不持久化
    var hostAddress by mutableStateOf("")
    var connectCode by mutableStateOf("")

    // 直连 WSS：DNS A/AAAA 解析结果、探测进度与证书确认弹层
    var lastResolution by mutableStateOf<DnsResolution?>(null)
    var directProbing by mutableStateOf(false)
    var directCertDialog by mutableStateOf<DirectCertDialog?>(null)
    private val tofuStore: TofuStore? by lazy {
        tofuStoreOverride ?: appContext?.let { SharedPreferencesTofuStore(it) }
    }

    // 首次配对 SAS 确认弹层与已配对主机列表（T6.2）
    var pairingDialog by mutableStateOf<PairingDialog?>(null)
    var pairedHosts by mutableStateOf<List<PairedHost>>(emptyList())
    private val pairingStore: PairingStore? by lazy {
        pairingStoreOverride ?: appContext?.let { SharedPreferencesPairingStore(it) }
    }
    private val recentStore: RecentConnectionStore? by lazy {
        recentStoreOverride ?: appContext?.let { SharedPreferencesRecentConnectionStore(it) }
    }

    // 最近成功连接过的主机（来自本机持久化记录）
    var recentConnections by mutableStateOf<List<RecentConnection>>(emptyList())
        private set

    init {
        refreshPairedHosts()
        recentConnections = recentStore?.list() ?: emptyList()
        recentConnections.firstOrNull()?.let {
            hostAddress = it.url
        }
    }

    // 真实会话状态（connectRemote 使用）
    var realConnecting by mutableStateOf(false)
    var remoteWidth by mutableStateOf(0)
    var remoteHeight by mutableStateOf(0)
    var remoteFrame by mutableStateOf<Bitmap?>(null)
    var videoTrack by mutableStateOf<VideoTrack?>(null)
    var videoActive by mutableStateOf(false)
    var fps by mutableStateOf(0f)
    var bitrateKbps by mutableStateOf(0)
    var rttMs by mutableStateOf(0)
    var shiftOn by mutableStateOf(false)
    var reconnecting by mutableStateOf(false)
    var reconnectAttempt by mutableStateOf(0)
    var waitingForHost by mutableStateOf(false)
    var clipboardSync by mutableStateOf(true)
    // 本地画面缩放（1.0–4.0）与平移（归一化偏移），仅影响本地显示与坐标映射
    var zoom by mutableStateOf(1f)
    var panX by mutableStateOf(0f)
    var panY by mutableStateOf(0f)
    private var session: RemoteSession? = null
    private var reconnectParams: ConnectParams? = null
    private var reconnectRunnable: Runnable? = null
    private val mainHandler: Handler by lazy { Handler(Looper.getMainLooper()) }
    private var clipboardManager: ClipboardManager? = null
    private var clipboardListener: ClipboardManager.OnPrimaryClipChangedListener? = null
    private var lastClipboardText: String? = null
    private var lastClipboardImageRaw: ByteArray? = null
    private var videoEglBase: EglBase? = null

    // 会话
    var deviceName by mutableStateOf("")
    var connectingStep by mutableStateOf(0)
    var keyboardVisible by mutableStateOf(false)
    var hudCollapsed by mutableStateOf(false)
    var dragActive by mutableStateOf(false)
    var inputMode by mutableStateOf(InputMode.Mouse)
    var watchOnly by mutableStateOf(false)
    var terminalVisible by mutableStateOf(false)
    var terminalRunning by mutableStateOf(false)
    var terminalBackend by mutableStateOf<String?>(null)
    var terminalInput by mutableStateOf("")
    var terminalOutput by mutableStateOf("")
    var terminalHistory by mutableStateOf<List<String>>(emptyList())
    var terminalHistoryIndex by mutableStateOf(-1)
    var filePanelVisible by mutableStateOf(false)
    var fileName by mutableStateOf("")
    var fileSize by mutableStateOf(0L)
    var fileSent by mutableStateOf(0L)
    var fileSpeedBps by mutableStateOf(0L)
    var fileQueueCount by mutableStateOf(0)
    var fileScanning by mutableStateOf(false)
    var fileEtaSeconds by mutableStateOf(-1L)
    var fileStatus by mutableStateOf("")
    var fileSending by mutableStateOf(false)
    var fileError by mutableStateOf<String?>(null)
    var monitors by mutableStateOf<List<RemoteMonitor>>(emptyList())
    var currentMonitor by mutableStateOf(0)
    var monitorPanelVisible by mutableStateOf(false)
    var audioAvailable by mutableStateOf(false)
    var audioMuted by mutableStateOf(false)
    var windows by mutableStateOf<List<RemoteWindow>>(emptyList())
    var currentWindow by mutableStateOf(-1)
    var windowPanelVisible by mutableStateOf(false)
    private var pendingFileUri: Uri? = null
    private var pendingFileId: String? = null
    private val pendingFiles = ArrayDeque<Uri>()
    private var folderScanGeneration = 0
    @Volatile private var fileCancelRequested = false
    private var fileSendThread: Thread? = null
    private var keepAliveStarted = false
    private var touchDown = false
    val mods = mutableStateListOf<String>()
    var cursorX by mutableStateOf(0.5f)
    var cursorY by mutableStateOf(0.5f)
    var cursorBitmap by mutableStateOf<Bitmap?>(null)
    var cursorHotX by mutableStateOf(0)
    var cursorHotY by mutableStateOf(0)
    var cursorVisible by mutableStateOf(false)

    // 设置
    var quality by mutableStateOf("hd")
    var keepAwake by mutableStateOf(true)
    var cursorSensitivity by mutableStateOf(1f)
    var scrollSensitivity by mutableStateOf(1f)

    // Toast（单条展示，2.2 秒自动消失）
    var toast by mutableStateOf<ToastMsg?>(null)
    private var toastSeq = 0L

    fun showToast(text: String) {
        toast = ToastMsg(++toastSeq, text)
    }

    fun navigate(next: MzScreen) {
        screen = next
        keyboardVisible = false
        refreshPairedHosts()
    }

    fun refreshPairedHosts() {
        pairedHosts = pairingStore?.list() ?: emptyList()
    }

    private fun logInfo(message: String) {
        if (appContext != null) Log.i(TAG, message)
    }

    /** 首次配对：用户核对 SAS 后选择“信任此设备”（保存配对记录并继续连接）或取消。 */
    fun confirmPairing(trust: Boolean) {
        val dialog = pairingDialog ?: return
        pairingDialog = null
        val active = session
        if (trust) {
            val record = PairedHost(
                pubkey = dialog.peerPubkey,
                name = dialog.peerName,
                lastSas = dialog.sasCode,
                pairedAt = System.currentTimeMillis(),
            )
            pairingStore?.trust(record)
            refreshPairedHosts()
            logInfo(
                "已信任此设备并保存配对记录: ${dialog.peerName} sas=${dialog.sasCode} key=${dialog.peerPubkey.take(12)}…",
            )
            showToast("已信任此设备")
            active?.resolvePairing(true)
            return
        }
        logInfo("用户拒绝配对: ${dialog.peerName} sas=${dialog.sasCode}")
        if (active != null) {
            // 先清空当前会话引用，避免 resolvePairing(false) 的 onError 回调再触发自动重连。
            session = null
            active.resolvePairing(false)
        }
        resetAfterPairingRejected()
        showToast("已取消：未信任此设备")
    }

    /** 忘记已配对主机：下次连接需重新核对 SAS 确认码。 */
    fun forgetPairedHost(pubkey: String) {
        pairingStore?.forget(pubkey)
        refreshPairedHosts()
        logInfo("已移除配对记录: ${pubkey.take(12)}…")
        showToast("已移除配对记录，下次连接需重新核对 SAS")
    }

    private fun resetAfterPairingRejected() {
        cancelReconnect()
        reconnectParams = null
        realConnecting = false
        reconnecting = false
        reconnectAttempt = 0
        remoteFrame = null
        videoTrack = null
        videoActive = false
        fps = 0f
        bitrateKbps = 0
        rttMs = 0
        dragActive = false
        touchDown = false
        zoom = 1f
        panX = 0f
        panY = 0f
        stopClipboardWatch()
        screen = MzScreen.Home
        keyboardVisible = false
        mods.clear()
        shiftOn = false
    }

    /** 全应用共享的 EGL 上下文：解码工厂与 SurfaceViewRenderer 必须共享同一共享组才能显示视频。 */
    fun ensureVideoEglBase(): EglBase? {
        val ctx = appContext ?: return null
        videoEglBase?.let { return it }
        return try {
            val created = EglBase.create()
            videoEglBase = created
            created
        } catch (t: Throwable) {
            Log.w(TAG, "创建 EGL 上下文失败", t)
            null
        }
    }

    /** 发起真实连接：只需被控电脑的 IP/域名与连接码（6 位临时码或 MZP1. 加密永久长令牌）；wss 仍先解析 A/AAAA 并做证书指纹 TOFU。 */
    fun connectRemote() {
        if (screen == MzScreen.Connecting || directProbing) return
        val rawAddress = hostAddress.trim()
        val targetCode = connectCode.trim()
        if (rawAddress.isEmpty() || targetCode.isEmpty()) {
            showToast("请填写被控电脑的 IP/域名和连接码")
            return
        }
        if (!isValidConnectionCode(targetCode)) {
            showToast("连接码应为 6 位数字，或 MZP1. 开头的加密永久连接码")
            return
        }
        val ctx = appContext
        if (ctx == null) {
            showToast("当前环境无法建立连接")
            return
        }
        val endpoint = DirectEndpoint.parse(rawAddress)
        if (endpoint == null) {
            showToast("地址格式无效，请输入 IP、域名或完整的 ws/wss 地址")
            return
        }
        hostAddress = endpoint.url
        if (!endpoint.isSecure) {
            openSession(ConnectParams(endpoint.url, targetCode, null), isReconnect = false)
            return
        }
        startDirectProbe(endpoint, targetCode)
    }

    /** 后台线程解析域名并探测 wss 证书指纹，再按 TOFU 结果决定直连/弹窗确认/拒绝。 */
    private fun startDirectProbe(endpoint: DirectEndpoint, code: String) {
        directProbing = true
        Log.i(TAG, "开始直连探测: ${endpoint.url}")
        showToast("正在解析域名并探测证书指纹…")
        Thread({
            val result = runCatching { DirectTls.probe(endpoint, dns) }
            mainHandler.post {
                directProbing = false
                result.onSuccess { probe ->
                    lastResolution = probe.resolution
                    Log.i(
                        TAG,
                        "直连解析 ${endpoint.authority}: A=${probe.resolution.ipv4} AAAA=${probe.resolution.ipv6}",
                    )
                    Log.i(TAG, "TLS 探测完成 ${endpoint.authority} sha256=${probe.fingerprint}")
                    val stored = tofuStore?.get(endpoint.tofuKey)
                    when (val decision = DirectTls.evaluateTofu(stored, probe.fingerprint)) {
                        is TofuDecision.Trusted -> {
                            Log.i(TAG, "证书指纹已信任（TOFU 命中）: ${endpoint.tofuKey}")
                            openSession(
                                ConnectParams(endpoint.url, code, decision.fingerprint),
                                isReconnect = false,
                            )
                        }
                        is TofuDecision.FirstSeen -> {
                            Log.i(TAG, "首次连接，等待用户确认证书指纹: ${endpoint.tofuKey}")
                            directCertDialog = DirectCertDialog.Confirm(
                                endpoint = endpoint,
                                resolution = probe.resolution,
                                actualFingerprint = decision.fingerprint,
                                code = code,
                            )
                        }
                        is TofuDecision.Mismatch -> {
                            Log.w(
                                TAG,
                                "证书指纹变化，拒绝连接: ${endpoint.tofuKey} 期望=${decision.expected} 实际=${decision.actual}",
                            )
                            directCertDialog = DirectCertDialog.Mismatch(
                                endpoint = endpoint,
                                resolution = probe.resolution,
                                actualFingerprint = decision.actual,
                                expectedFingerprint = decision.expected,
                            )
                        }
                    }
                }.onFailure { t ->
                    Log.w(TAG, "直连探测失败 ${endpoint.authority}", t)
                    showToast("直连探测失败：${DirectTls.describeError(t)}")
                }
            }
        }, "direct-tls-probe").start()
    }

    /** 首次连接：用户确认指纹后持久化 TOFU 并继续建立会话。 */
    fun confirmDirectCertificate() {
        val dialog = directCertDialog as? DirectCertDialog.Confirm ?: return
        tofuStore?.put(dialog.endpoint.tofuKey, dialog.actualFingerprint)
        Log.i(TAG, "已信任并保存证书指纹: ${dialog.endpoint.tofuKey} -> ${dialog.actualFingerprint}")
        directCertDialog = null
        openSession(
            ConnectParams(dialog.endpoint.url, dialog.code, dialog.actualFingerprint),
            isReconnect = false,
        )
    }

    /** 关闭证书确认/不匹配弹层：首次确认为取消连接，不匹配弹层仅关闭。 */
    fun cancelDirectCertificate() {
        val dialog = directCertDialog ?: return
        directCertDialog = null
        if (dialog is DirectCertDialog.Confirm) showToast("已取消连接")
    }

    /** 已保存指纹与当前证书不一致时，仅允许用户明确清除旧信任记录后重新连接确认。 */
    fun clearDirectCertificateTrust() {
        val dialog = directCertDialog as? DirectCertDialog.Mismatch ?: return
        tofuStore?.remove(dialog.endpoint.tofuKey)
        Log.i(TAG, "已清除证书信任记录: ${dialog.endpoint.tofuKey}")
        directCertDialog = null
        showToast("已清除 ${dialog.endpoint.authority} 的证书信任记录，请重新连接确认")
    }

    private fun openSession(
        params: ConnectParams,
        isReconnect: Boolean,
    ) {
        val ctx = appContext ?: return
        if (!isReconnect) {
            reconnectParams = params
            cancelReconnect()
        }
        session?.disconnect()
        session = null
        realConnecting = true
        if (!isReconnect) {
            deviceName = DirectEndpoint.parse(params.url)?.host?.ifBlank { DEFAULT_DEVICE_NAME }
                ?: DEFAULT_DEVICE_NAME
            pairingDialog = null
            keyboardVisible = false
            connectingStep = 0
            cursorX = 0.5f
            cursorY = 0.5f
            remoteWidth = 0
            remoteHeight = 0
            remoteFrame = null
            videoTrack = null
            videoActive = false
            fps = 0f
            bitrateKbps = 0
            rttMs = 0
            shiftOn = false
            dragActive = false
            touchDown = false
            mods.clear()
            zoom = 1f
            panX = 0f
            panY = 0f
            screen = MzScreen.Connecting
            reconnecting = false
            reconnectAttempt = 0
        }
        var wasConnected = false
        val eglContext = ensureVideoEglBase()?.eglBaseContext
        lateinit var created: RemoteSession
        created = RemoteSession(ctx.applicationContext, object : RemoteSession.Listener {
            override fun onStep(step: Int) {
                if (session !== created) return
                if (screen == MzScreen.Connecting && !reconnecting) connectingStep = step
            }

            override fun onConnected(peerName: String, remoteWidth: Int, remoteHeight: Int) {
                if (session !== created) return
                wasConnected = true
                val recovered = reconnecting
                reconnecting = false
                reconnectAttempt = 0
                waitingForHost = false
                realConnecting = false
                val params = reconnectParams
                val fallbackName = params?.url?.let { DirectEndpoint.parse(it)?.host }
                    ?.ifBlank { DEFAULT_DEVICE_NAME } ?: DEFAULT_DEVICE_NAME
                val resolvedName = peerName.ifBlank { fallbackName }
                deviceName = resolvedName
                params?.let { rememberRecentConnection(it.url, resolvedName) }
                this@AppState.remoteWidth = remoteWidth.takeIf { it > 0 } ?: 1920
                this@AppState.remoteHeight = remoteHeight.takeIf { it > 0 } ?: 1080
                cursorX = 0.5f
                cursorY = 0.5f
                cursorBitmap = null
                cursorHotX = 0
                cursorHotY = 0
                cursorVisible = false
                watchOnly = false
                val resumeTerminal = terminalVisible
                terminalRunning = false
                terminalBackend = null
                terminalInput = ""
                if (!resumeTerminal) terminalOutput = ""
                terminalVisible = resumeTerminal
                filePanelVisible = false
                fileName = ""
                fileSize = 0L
                fileSent = 0L
                fileSpeedBps = 0L
                fileEtaSeconds = -1L
                fileStatus = ""
                fileSending = false
                fileError = null
                pendingFileUri = null
                pendingFileId = null
                pendingFiles.clear()
                fileQueueCount = 0
                fileScanning = false
                folderScanGeneration += 1
                fileCancelRequested = false
                monitors = emptyList()
                currentMonitor = 0
                monitorPanelVisible = false
                windows = emptyList()
                currentWindow = -1
                windowPanelVisible = false
                keyboardVisible = false
                hudCollapsed = false
                screen = MzScreen.Session
                applyStreamConfig()
                startClipboardWatch()
                created.sendCursorMode(true)
                startSessionKeepAlive()
                audioAvailable = created.hasRemoteAudio()
                created.setAudioMuted(audioMuted)
                if (resumeTerminal) {
                    created.openTerminal()
                }
                Log.i(TAG, if (recovered) "重连成功 $deviceName" else "已连接 $deviceName")
                showToast(if (recovered) "已重新连接 $deviceName" else "已连接 $deviceName · 局域网直连")
            }

            override fun onFrame(bitmap: Bitmap, fps: Float, kbps: Int) {
                if (session !== created) return
                remoteFrame = bitmap
                this@AppState.fps = fps
                bitrateKbps = kbps
            }

            override fun onVideoTrack(track: VideoTrack) {
                if (session !== created) return
                videoTrack = track
                videoActive = false
                Log.i(TAG, "收到远端 H.264 视频轨: ${track.id()}")
            }

            override fun onVideoStats(fps: Float, kbps: Int) {
                if (session !== created) return
                if (videoActive || videoTrack != null) {
                    this@AppState.fps = fps
                    bitrateKbps = kbps
                }
            }

            override fun onRtt(rttMs: Int) {
                if (session !== created) return
                this@AppState.rttMs = rttMs
            }

            override fun onClipboard(text: String) {
                if (session !== created) return
                applyRemoteClipboard(text)
            }

            override fun onClipboardImage(jpeg: ByteArray) {
                if (session !== created) return
                applyRemoteClipboardImage(jpeg)
            }

            override fun onCursorPosition(x: Float, y: Float, visible: Boolean) {
                if (session !== created) return
                cursorX = x.coerceIn(0f, 1f)
                cursorY = y.coerceIn(0f, 1f)
                cursorVisible = visible
            }

            override fun onCursorShape(bitmap: Bitmap, hotX: Int, hotY: Int) {
                if (session !== created) return
                cursorBitmap = bitmap
                cursorHotX = hotX
                cursorHotY = hotY
            }

            override fun onTerminalOpened(cols: Int, rows: Int, backend: String?) {
                if (session !== created) return
                terminalRunning = true
                terminalBackend = backend
                if (terminalOutput.isEmpty()) {
                    val backendLabel = when (backend) {
                        "conpty" -> "ConPTY"
                        "pipe" -> "管道回退"
                        else -> "PowerShell"
                    }
                    appendTerminalOutput("远程终端已连接（$backendLabel · ${cols}×${rows}）\n")
                }
            }

            override fun onTerminalOutput(text: String) {
                if (session !== created) return
                appendTerminalOutput(text)
            }

            override fun onTerminalExit(code: Int?, error: String?) {
                if (session !== created) return
                terminalRunning = false
                val message = when {
                    error != null -> "终端错误：$error\n"
                    code != null -> "终端已退出（code=$code）\n"
                    else -> "终端已关闭\n"
                }
                appendTerminalOutput("\n$message")
            }

            override fun onFileAccepted(id: String, offset: Long) {
                if (session !== created) return
                if (id != pendingFileId) return
                if (offset >= fileSize) {
                    fileSending = false
                    fileSent = fileSize
                    fileStatus = "目标文件已存在且内容一致"
                    finishCurrentFileAndContinue()
                    return
                }
                fileSent = offset
                fileStatus = "正在发送…"
                startFileSender(created, id, offset)
            }

            override fun onFileRejected(id: String, reason: String) {
                if (session !== created) return
                if (id != pendingFileId) return
                fileSending = false
                fileError = translateFileReason(reason)
                fileStatus = "接收端拒绝：${fileError}"
                finishCurrentFileAndContinue()
            }

            override fun onFileResult(id: String, ok: Boolean, reason: String?) {
                if (session !== created) return
                if (id != pendingFileId) return
                fileSending = false
                fileCancelRequested = false
                if (ok) {
                    fileError = null
                    fileSent = fileSize
                    fileSpeedBps = 0L
                    fileEtaSeconds = -1L
                    fileStatus = "已完成（SHA-256 校验通过）"
                } else {
                    fileError = reason?.let(::translateFileReason) ?: "未知错误"
                    fileSpeedBps = 0L
                    fileEtaSeconds = -1L
                    fileStatus = "发送失败：${fileError}"
                }
                finishCurrentFileAndContinue()
            }

            override fun onRemoteSizeChanged(width: Int, height: Int) {
                if (session !== created) return
                remoteWidth = width.takeIf { it > 0 } ?: remoteWidth
                remoteHeight = height.takeIf { it > 0 } ?: remoteHeight
                cursorX = 0.5f
                cursorY = 0.5f
                zoom = 1f
                panX = 0f
                panY = 0f
            }

            override fun onMonitorList(monitors: List<RemoteMonitor>, current: Int) {
                if (session !== created) return
                this@AppState.monitors = monitors
                currentMonitor = current
            }

            override fun onAudioTrackAvailable(available: Boolean) {
                if (session !== created) return
                audioAvailable = available
            }

            override fun onWindowList(windows: List<RemoteWindow>, current: Int) {
                if (session !== created) return
                this@AppState.windows = windows
                currentWindow = current
            }

            override fun onClosed(reason: String) {
                if (session !== created) return
                handleDrop(created, reason, wasConnected || isReconnect)
            }

            override fun onError(message: String) {
                if (session !== created) return
                if (wasConnected || isReconnect) {
                    handleDrop(created, message, true)
                } else {
                    failInitial(created, message)
                }
            }

            override fun onSasReady(sasCode: String, peerName: String, peerPubkey: String) {
                if (session !== created) return
                val displayName = peerName.ifBlank {
                    reconnectParams?.url?.let { DirectEndpoint.parse(it)?.host }
                        ?.ifBlank { DEFAULT_DEVICE_NAME } ?: DEFAULT_DEVICE_NAME
                }
                if (pairingStore?.find(peerPubkey) != null) {
                    logInfo("已配对主机，跳过 SAS 确认: $displayName sas=$sasCode key=${peerPubkey.take(12)}…")
                    created.resolvePairing(true)
                } else {
                    logInfo("首次配对，等待用户核对 SAS: $displayName sas=$sasCode key=${peerPubkey.take(12)}…")
                    pairingDialog = PairingDialog(
                        sasCode = sasCode,
                        peerName = displayName,
                        peerPubkey = peerPubkey,
                    )
                }
            }
        }, eglContext)
        session = created
        created.connect(params.url, params.code, params.tlsFingerprint, dns)
    }

    /** 已连接会话意外断开：保持会话页并自动重连（最多 [MAX_RECONNECT_ATTEMPTS] 次）。 */
    private fun handleDrop(created: RemoteSession, reason: String, wasConnected: Boolean) {
        if (session !== created) return
        session = null
        pairingDialog = null
        realConnecting = false
        remoteFrame = null
        videoTrack = null
        videoActive = false
        fps = 0f
        bitrateKbps = 0
        rttMs = 0
        dragActive = false
        touchDown = false
        mods.clear()
        shiftOn = false
        stopClipboardWatch()
        val params = reconnectParams
        val codeRejected = isNonRetryableFailure(reason)
        if (!wasConnected || params == null || appContext == null || codeRejected) {
            val failedRetries = reconnectAttempt
            reconnecting = false
            reconnectAttempt = 0
            waitingForHost = false
            if (codeRejected) reconnectParams = null
            screen = MzScreen.Home
            keyboardVisible = false
            terminalVisible = false
            terminalRunning = false
            terminalBackend = null
            terminalOutput = ""
            showToast(
                if (failedRetries > 0) "重连失败：$reason"
                else if (wasConnected) "连接已断开：$reason"
                else "连接失败：$reason",
            )
            stopSessionKeepAlive()
            return
        }
        reconnectAttempt += 1
        reconnecting = true
        waitingForHost = reconnectAttempt > MAX_RECONNECT_ATTEMPTS
        screen = MzScreen.Session
        keyboardVisible = false
        val attempt = reconnectAttempt
        if (waitingForHost) {
            Log.i(TAG, "被控端未上线，持续等待（第 $attempt 次尝试）")
            if (attempt == MAX_RECONNECT_ATTEMPTS + 1) {
                showToast("被控端未上线，正在持续等待…")
            }
        } else {
            Log.i(TAG, "连接中断（$reason），准备第 $attempt/$MAX_RECONNECT_ATTEMPTS 次重连")
            showToast("连接中断：$reason，正在重连（$attempt/$MAX_RECONNECT_ATTEMPTS）…")
        }
        scheduleReconnect(attempt)
    }

    private fun failInitial(created: RemoteSession, message: String) {
        if (session !== created) return
        session = null
        pairingDialog = null
        realConnecting = false
        remoteFrame = null
        videoTrack = null
        videoActive = false
        fps = 0f
        bitrateKbps = 0
        rttMs = 0
        dragActive = false
        touchDown = false
        screen = MzScreen.Home
        keyboardVisible = false
        mods.clear()
        shiftOn = false
        reconnecting = false
        reconnectAttempt = 0
        waitingForHost = false
        stopSessionKeepAlive()
        terminalVisible = false
        terminalRunning = false
        terminalBackend = null
        terminalOutput = ""
        showToast(message)
    }

    private fun scheduleReconnect(attempt: Int) {
        reconnectRunnable?.let { mainHandler.removeCallbacks(it) }
        val delayMs = reconnectDelayMs(attempt, waitingForHost)
        val runnable = Runnable {
            reconnectRunnable = null
            if (!reconnecting) return@Runnable
            val params = reconnectParams ?: return@Runnable
            openSession(params, isReconnect = true)
        }
        reconnectRunnable = runnable
        mainHandler.postDelayed(runnable, delayMs)
    }

    private fun cancelReconnectTimer() {
        reconnectRunnable?.let { mainHandler.removeCallbacks(it) }
        reconnectRunnable = null
    }

    private fun cancelReconnect() {
        cancelReconnectTimer()
        reconnecting = false
        reconnectAttempt = 0
        waitingForHost = false
    }

    /** 网络恢复（ConnectivityManager 回调）：若在等待重连则立即重试。 */
    fun onNetworkAvailable() {
        if (!reconnecting || realConnecting) return
        val params = reconnectParams ?: return
        cancelReconnectTimer()
        Log.i(TAG, "网络已恢复，立即尝试重连")
        openSession(params, isReconnect = true)
    }

    /** 网络断开提示（会话进行中）。 */
    fun onNetworkLost() {
        if (screen == MzScreen.Session) {
            Log.i(TAG, "网络已断开")
            showToast("网络已断开，等待恢复后自动重连")
        }
    }

    /** 回到前台：恢复剪贴板监听；若正在等待重连则立即重试。 */
    /** 首个 H.264 视频帧已渲染：切换为视频画面显示（隐藏 JPEG 回退画面）。 */
    fun onVideoFirstFrame() {
        if (videoTrack != null && !videoActive) {
            videoActive = true
            Log.i(TAG, "H.264 视频首帧已渲染")
        }
    }

    fun onAppForeground() {
        session?.setForeground(true)
        if (screen == MzScreen.Session && session != null && !reconnecting) {
            startClipboardWatch()
        }
        if (reconnecting && !realConnecting) {
            val params = reconnectParams ?: return
            cancelReconnectTimer()
            Log.i(TAG, "回到前台，立即尝试重连")
            openSession(params, isReconnect = true)
        }
    }

    /** 进入后台：暂停剪贴板监听与心跳超时判定（保持连接）。 */
    fun onAppBackground() {
        session?.setForeground(false)
        stopClipboardWatch()
    }

    private fun startSessionKeepAlive() {
        if (keepAliveStarted) return
        val context = appContext ?: return
        SessionKeepAliveService.start(context)
        keepAliveStarted = true
    }

    private fun stopSessionKeepAlive() {
        if (!keepAliveStarted) return
        appContext?.let { SessionKeepAliveService.stop(it) }
        keepAliveStarted = false
    }

    private fun ensureClipboardManager(): ClipboardManager? {
        clipboardManager?.let { return it }
        val ctx = appContext ?: return null
        val manager = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return null
        clipboardManager = manager
        return manager
    }

    private fun readLocalClipboard(): String? {
        val manager = ensureClipboardManager() ?: return null
        val ctx = appContext ?: return null
        return try {
            val clip = manager.primaryClip ?: return null
            if (clip.itemCount <= 0) return null
            val description = manager.primaryClipDescription
            if (description != null &&
                !description.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) &&
                !description.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)
            ) {
                return null
            }
            clip.getItemAt(0).coerceToText(ctx)?.toString()
        } catch (t: Throwable) {
            Log.w(TAG, "读取手机剪贴板失败", t)
            null
        }
    }

    private fun startClipboardWatch() {
        if (appContext == null) return
        val manager = ensureClipboardManager() ?: return
        lastClipboardText = readLocalClipboard()
        lastClipboardImageRaw = readLocalClipboardImageBytes()
        if (clipboardListener != null) return
        val listener = ClipboardManager.OnPrimaryClipChangedListener { onLocalClipboardChanged() }
        clipboardListener = listener
        try {
            manager.addPrimaryClipChangedListener(listener)
        } catch (t: Throwable) {
            Log.w(TAG, "注册剪贴板监听失败", t)
            clipboardListener = null
        }
    }

    private fun stopClipboardWatch() {
        val manager = clipboardManager ?: return
        clipboardListener?.let {
            try {
                manager.removePrimaryClipChangedListener(it)
            } catch (_: Throwable) {
            }
        }
        clipboardListener = null
    }

    private fun onLocalClipboardChanged() {
        if (watchOnly) return
        if (!clipboardSync) return
        if (screen != MzScreen.Session || reconnecting) return
        val text = readLocalClipboard()?.takeIf { it.isNotBlank() }
        if (text != null) {
            if (text == lastClipboardText) return
            lastClipboardText = text
            lastClipboardImageRaw = null
            val outbound =
                if (text.length > CLIPBOARD_MAX_CHARS) text.substring(0, CLIPBOARD_MAX_CHARS) else text
            session?.sendClipboard(outbound)
            Log.i(TAG, "已发送手机剪贴板到电脑 chars=${outbound.length}")
            showToast("已发送手机剪贴板到电脑")
            return
        }
        val raw = readLocalClipboardImageBytes() ?: return
        if (lastClipboardImageRaw?.contentEquals(raw) == true) return
        val encoded = encodeClipboardImageJpeg(raw) ?: return
        lastClipboardText = null
        lastClipboardImageRaw = raw
        session?.sendClipboardImage(encoded.first, encoded.second, encoded.third)
        Log.i(TAG, "已发送手机剪贴板图片到电脑 bytes=${encoded.first.size}")
        showToast("已发送手机剪贴板图片到电脑")
    }

    /** 收到电脑剪贴板：写入 Android 剪贴板并记录去回声。 */
    private fun applyRemoteClipboard(text: String) {
        if (!clipboardSync) return
        if (text == lastClipboardText) return
        lastClipboardText = text
        lastClipboardImageRaw = null
        try {
            ensureClipboardManager()?.setPrimaryClip(ClipData.newPlainText("猫爪远程", text))
        } catch (t: Throwable) {
            Log.w(TAG, "写入手机剪贴板失败", t)
        }
        Log.i(TAG, "已应用电脑剪贴板到手机 chars=${text.length}")
        showToast("已同步电脑剪贴板到手机")
    }

    /** 收到电脑剪贴板图片：保存到缓存目录并通过 FileProvider 写入 Android 剪贴板。 */
    private fun applyRemoteClipboardImage(jpeg: ByteArray) {
        if (!clipboardSync) return
        val ctx = appContext ?: return
        try {
            val dir = File(ctx.cacheDir, "clipboard").apply { mkdirs() }
            dir.listFiles()?.forEach { file -> if (file.isFile) file.delete() }
            val file = File(dir, "remote-${System.currentTimeMillis()}.jpg")
            file.writeBytes(jpeg)
            val uri = FileProvider.getUriForFile(
                ctx,
                "${ctx.packageName}.fileprovider",
                file,
            )
            val manager = ensureClipboardManager() ?: return
            lastClipboardText = null
            lastClipboardImageRaw = jpeg
            manager.setPrimaryClip(ClipData.newUri(ctx.contentResolver, "猫爪远程", uri))
            Log.i(TAG, "已应用电脑剪贴板图片到手机 bytes=${jpeg.size}")
            showToast("已同步电脑剪贴板图片到手机")
        } catch (t: Throwable) {
            Log.w(TAG, "写入手机剪贴板图片失败", t)
            showToast("剪贴板图片同步失败：${t.message ?: "未知错误"}")
        }
    }

    private fun readLocalClipboardImageBytes(): ByteArray? {
        val manager = ensureClipboardManager() ?: return null
        val description = manager.primaryClipDescription ?: return null
        if (!description.hasMimeType("image/*")) return null
        val clip = manager.primaryClip ?: return null
        if (clip.itemCount == 0) return null
        val uri = clip.getItemAt(0).uri ?: return null
        val ctx = appContext ?: return null
        return try {
            ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        } catch (t: Throwable) {
            Log.w(TAG, "读取剪贴板图片失败", t)
            null
        }
    }

    /** 把本地剪贴板图片缩放到 1280 内并压缩为不超过上限的 JPEG。 */
    private fun encodeClipboardImageJpeg(raw: ByteArray): Triple<ByteArray, Int, Int>? {
        return try {
            val bitmap = BitmapFactory.decodeByteArray(raw, 0, raw.size) ?: return null
            val maxSide = maxOf(bitmap.width, bitmap.height)
            val scale = if (maxSide > CLIPBOARD_IMAGE_MAX_WIDTH) {
                CLIPBOARD_IMAGE_MAX_WIDTH.toFloat() / maxSide
            } else {
                1f
            }
            val scaled = if (scale < 1f) {
                Bitmap.createScaledBitmap(
                    bitmap,
                    (bitmap.width * scale).toInt().coerceAtLeast(1),
                    (bitmap.height * scale).toInt().coerceAtLeast(1),
                    true,
                )
            } else {
                bitmap
            }
            for (quality in listOf(70, 55, 40)) {
                val out = ByteArrayOutputStream()
                scaled.compress(Bitmap.CompressFormat.JPEG, quality, out)
                val bytes = out.toByteArray()
                if (bytes.size <= CLIPBOARD_IMAGE_MAX_BYTES) {
                    return Triple(bytes, scaled.width, scaled.height)
                }
            }
            null
        } catch (t: Throwable) {
            Log.w(TAG, "压缩剪贴板图片失败", t)
            null
        }
    }

    /** 设置页开关：剪贴板同步（开启时以当前手机剪贴板为基线，避免误发旧内容）。 */
    fun updateClipboardSync(enabled: Boolean) {
        clipboardSync = enabled
        if (enabled && screen == MzScreen.Session) {
            lastClipboardText = readLocalClipboard()
            lastClipboardImageRaw = readLocalClipboardImageBytes()
        }
        showToast(if (enabled) "剪贴板同步已开启" else "剪贴板同步已关闭")
    }

    private fun rememberRecentConnection(url: String, name: String) {
        val normalizedUrl = url.trim()
        val record = RecentConnection(
            url = normalizedUrl,
            name = name.trim().ifBlank { DEFAULT_DEVICE_NAME },
            lastConnectedAt = System.currentTimeMillis(),
        )
        val store = recentStore
        if (store != null) {
            store.remember(record)
            recentConnections = store.list()
        } else {
            recentConnections = (listOf(record) + recentConnections.filterNot {
                it.url == record.url
            }).sortedByDescending { it.lastConnectedAt }.take(8)
        }
    }

    /** 点击最近连接：回填 IP/域名，连接码仍需用户手动输入（不保存任何连接码）。 */
    fun selectRecentConnection(connection: RecentConnection) {
        hostAddress = connection.url
        connectCode = ""
        lastResolution = null
        navigate(MzScreen.Home)
        showToast("已填入 ${connection.name}，请输入连接码后连接")
    }

    fun disconnect() {
        closeTerminal()
        val name = deviceName
        val active = session
        if (touchDown) {
            active?.sendTouch(0, "cancel", cursorX, cursorY)
            touchDown = false
        }
        session = null
        pairingDialog = null
        active?.disconnect()
        cancelReconnect()
        reconnectParams = null
        stopClipboardWatch()
        stopSessionKeepAlive()
        realConnecting = false
        remoteFrame = null
        videoTrack = null
        videoActive = false
        fps = 0f
        bitrateKbps = 0
        rttMs = 0
        dragActive = false
        zoom = 1f
        panX = 0f
        panY = 0f
        screen = MzScreen.Home
        keyboardVisible = false
        mods.clear()
        shiftOn = false
        showToast("已断开与 $name 的连接")
    }

    /** 会话左上角返回：断开并回到连接页，不弹断开提示。 */
    fun backToHome() {
        closeTerminal()
        val active = session
        if (touchDown) {
            active?.sendTouch(0, "cancel", cursorX, cursorY)
            touchDown = false
        }
        session = null
        pairingDialog = null
        active?.disconnect()
        cancelReconnect()
        reconnectParams = null
        stopClipboardWatch()
        stopSessionKeepAlive()
        realConnecting = false
        remoteFrame = null
        videoTrack = null
        videoActive = false
        fps = 0f
        bitrateKbps = 0
        rttMs = 0
        dragActive = false
        zoom = 1f
        panX = 0f
        panY = 0f
        screen = MzScreen.Home
        keyboardVisible = false
        mods.clear()
        shiftOn = false
    }

    /** 被控端离线等待期间取消自动重连并回到连接页。 */
    fun cancelWaitingForHost() {
        if (!waitingForHost) return
        backToHome()
    }

    /** 把画面显示区域内的归一化坐标换算为远端归一化坐标（考虑本地缩放/平移）。 */
    fun displayToRemote(dx: Float, dy: Float): Pair<Float, Float> {
        val z = zoom
        if (z <= 1.0001f) {
            return dx.coerceIn(0f, 1f) to dy.coerceIn(0f, 1f)
        }
        val rx = (dx - 0.5f - panX) / z + 0.5f
        val ry = (dy - 0.5f - panY) / z + 0.5f
        return rx.coerceIn(0f, 1f) to ry.coerceIn(0f, 1f)
    }

    /**
     * 双指捏合缩放：factor > 1 放大、< 1 缩小；以显示区域内的焦点 (focusX, focusY) 为中心，
     * 保持焦点下的远端内容不跳动。缩到 1.0 时自动还原平移。
     */
    fun zoomAt(factor: Float, focusX: Float, focusY: Float) {
        val oldZoom = zoom
        val target = (oldZoom * factor).coerceIn(1f, 4f)
        if (target <= 1.001f) {
            zoom = 1f
            panX = 0f
            panY = 0f
            return
        }
        val fx = focusX - 0.5f
        val fy = focusY - 0.5f
        val maxPan = (target - 1f) / 2f
        panX = (fx - (target / oldZoom) * (fx - panX)).coerceIn(-maxPan, maxPan)
        panY = (fy - (target / oldZoom) * (fy - panY)).coerceIn(-maxPan, maxPan)
        zoom = target
    }

    /** 放大状态下双指拖动平移（dx/dy 为显示区域归一化位移）。 */
    fun panBy(dx: Float, dy: Float) {
        val maxPan = (zoom - 1f) / 2f
        if (maxPan <= 0f) return
        panX = (panX + dx).coerceIn(-maxPan, maxPan)
        panY = (panY + dy).coerceIn(-maxPan, maxPan)
    }

    /** 直接触摸远端画面：移动到归一化坐标并点击。 */
    fun sendTap(x: Float, y: Float, button: Int = 1) {
        if (watchOnly) return
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        val active = session ?: return
        active.sendMouseMove(nx, ny)
        active.sendMouseButton(button, true)
        active.sendMouseButton(button, false)
    }

    /** 移动远端鼠标到归一化坐标。 */
    fun sendMouseMove(x: Float, y: Float) {
        if (watchOnly) return
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        session?.sendMouseMove(nx, ny)
    }

    /**
     * 鼠标模式（触控板）：按相对位移移动光标，不把手指位置直接映射成绝对坐标。
     * dx/dy 是本次移动量占画面宽/高的比例；慢速细调 1.35×，快速滑动最多约 2.1×。
     */
    fun moveCursorBy(dx: Float, dy: Float) {
        if (watchOnly) return
        if (dx == 0f && dy == 0f) return
        val speed = kotlin.math.sqrt(dx * dx + dy * dy)
        val gain = 1.35f * (1f + (speed / 0.06f).coerceIn(0f, 1f) * 0.55f) *
            cursorSensitivity.coerceIn(0.5f, 2f)
        cursorX = (cursorX + dx * gain).coerceIn(0f, 1f)
        cursorY = (cursorY + dy * gain).coerceIn(0f, 1f)
        session?.sendMouseMove(cursorX, cursorY)
    }

    /** 鼠标模式：长按达到阈值后在当前光标处按下左键（不移动光标、不跳变）。 */
    fun beginDragAtCursor() {
        if (watchOnly) return
        if (dragActive) return
        dragActive = true
        session?.sendMouseButton(1, true)
    }

    /** 在当前虚拟光标处点击（底栏右键/左键按钮使用）。 */
    fun sendClickAtCursor(button: Int = 1) {
        if (watchOnly) return
        val active = session ?: return
        active.sendMouseButton(button, true)
        active.sendMouseButton(button, false)
    }

    /**
     * 切换鼠标/触屏输入模式。切换时取消进行中的触摸或拖拽，避免远端触点保持按下。
     * 模式仅在本次进程内保留，不随连接码或地址持久化。
     */
    fun selectInputMode(mode: InputMode) {
        if (mode == inputMode) return
        if (touchDown) {
            session?.sendTouch(0, "cancel", cursorX, cursorY)
            touchDown = false
        }
        endDrag()
        inputMode = mode
        showToast(
            when (mode) {
                InputMode.Mouse -> "鼠标模式：触控手势模拟 Windows 鼠标"
                InputMode.Touch -> "触屏模式：直接触摸 Windows 屏幕"
            },
        )
    }

    /**
     * 仅观看模式：停止向远端发送鼠标/触摸/键盘/滚轮/剪贴板输入，只保留画面与音频。
     * 进入前先释放可能按住的触点/左键，避免远端一直保持按下。
     */
    fun updateWatchOnly(enabled: Boolean) {
        if (enabled == watchOnly) return
        if (enabled) {
            closeTerminal()
            if (fileSending) cancelFileSend()
            closeFilePanel()
            if (touchDown) {
                session?.sendTouch(0, "cancel", cursorX, cursorY)
                touchDown = false
            }
            if (dragActive) {
                session?.sendMouseButton(1, false)
                dragActive = false
            }
        }
        watchOnly = enabled
        session?.sendWatchOnly(enabled)
        showToast(if (enabled) "仅观看模式：已暂停远端输入" else "已恢复远端控制")
    }

    fun toggleWatchOnly() {
        updateWatchOnly(!watchOnly)
    }

    /** 打开远程终端（PowerShell MVP）；仅观看模式下不允许。 */
    fun openTerminal() {
        if (watchOnly) {
            showToast("仅观看模式不能打开远程终端")
            return
        }
        val active = session ?: return
        terminalVisible = true
        terminalRunning = false
        terminalBackend = null
        terminalInput = ""
        terminalOutput = ""
        keyboardVisible = false
        active.openTerminal()
    }

    fun closeTerminal() {
        if (!terminalVisible) return
        session?.closeTerminal()
        terminalVisible = false
        terminalRunning = false
        terminalBackend = null
    }

    fun clearTerminalOutput() {
        terminalOutput = ""
    }

    /** 发送终端输入框中的一行（PowerShell 按行执行命令）。 */
    fun sendTerminalLine() {
        val active = session ?: return
        val line = terminalInput
        terminalInput = ""
        if (!terminalRunning) {
            appendTerminalOutput("终端尚未启动，请稍候…\n")
            return
        }
        if (line.isNotEmpty()) {
            // ConPTY/PowerShell 会回显输入，避免重复显示本地 ">" 行；管道终端无回显，保留提示。
            if (terminalBackend != "conpty") {
                appendTerminalOutput("> $line\n")
            }
            if (line.isNotBlank() && terminalHistory.lastOrNull() != line) {
                terminalHistory = (terminalHistory + line).takeLast(50)
            }
            terminalHistoryIndex = -1
        }
        active.sendTerminalInput((line + "\r\n").toByteArray(Charsets.UTF_8))
    }

    /** step<0 上一条，step>0 下一条；回到 -1 时清空输入。 */
    fun recallTerminalHistory(step: Int) {
        if (terminalHistory.isEmpty()) return
        val next = if (terminalHistoryIndex < 0) {
            if (step < 0) terminalHistory.lastIndex else -1
        } else {
            (terminalHistoryIndex + step).coerceIn(-1, terminalHistory.lastIndex)
        }
        terminalHistoryIndex = next
        terminalInput = if (next < 0) "" else terminalHistory[next]
    }

    private fun appendTerminalOutput(text: String) {
        terminalOutput = (terminalOutput + text).takeLast(TERMINAL_MAX_CHARS)
    }

    fun openFilePanel() {
        if (watchOnly) {
            showToast("仅观看模式不能发送文件")
            return
        }
        filePanelVisible = true
    }

    fun closeFilePanel() {
        if (fileScanning) {
            folderScanGeneration += 1
            fileScanning = false
            fileStatus = ""
        }
        filePanelVisible = false
    }

    fun openMonitorPanel() {
        if (monitors.isEmpty()) {
            showToast("被控端尚未上报显示器列表")
            return
        }
        monitorPanelVisible = true
    }

    fun closeMonitorPanel() {
        monitorPanelVisible = false
    }

    fun selectMonitor(index: Int) {
        if (index == currentMonitor) {
            monitorPanelVisible = false
            session?.sendSelectMonitor(index)
            showToast("正在重新初始化当前显示器…")
            return
        }
        session?.sendSelectMonitor(index)
        monitorPanelVisible = false
        showToast("正在切换显示器…")
    }

    fun openWindowPanel() {
        if (windows.isEmpty() && currentWindow < 0) {
            showToast("被控端尚未上报应用窗口")
            return
        }
        windowPanelVisible = true
    }

    fun closeWindowPanel() {
        windowPanelVisible = false
    }

    fun refreshWindows() {
        session?.requestWindowList()
        showToast("正在刷新应用列表…")
    }

    fun selectWindow(index: Int) {
        windowPanelVisible = false
        session?.sendSelectWindow(index)
        showToast(if (index < 0) "正在返回完整桌面…" else "正在切换远程应用…")
    }

    fun toggleAudioMute() {
        if (!audioAvailable) {
            showToast("当前会话没有远端声音")
            return
        }
        audioMuted = !audioMuted
        session?.setAudioMuted(audioMuted)
        showToast(if (audioMuted) "已静音远端声音" else "已恢复远端声音")
    }

    /** 选择文件后：加入发送队列，逐个计算 SHA-256 并发送 file_offer。 */
    fun sendPickedFile(uri: Uri) {
        sendPickedFiles(listOf(uri))
    }

    /** 批量选择文件：按选择顺序逐个发送。 */
    fun sendPickedFiles(uris: List<Uri>) {
        if (watchOnly) {
            showToast("仅观看模式不能发送文件")
            return
        }
        if (uris.isEmpty()) return
        if (fileSending || fileScanning || pendingFileUri != null) {
            showToast("已有文件正在发送，请稍后再选")
            return
        }
        pendingFiles.clear()
        pendingFiles.addAll(uris)
        fileQueueCount = pendingFiles.size
        startNextQueuedFile()
    }

    /** 选择文件夹后递归收集文件，加入发送队列。 */
    fun sendPickedFolder(treeUri: Uri) {
        if (watchOnly) {
            showToast("仅观看模式不能发送文件")
            return
        }
        if (fileSending || fileScanning || pendingFileUri != null) {
            showToast("已有文件正在发送，请稍后再选")
            return
        }
        fileScanning = true
        val generation = ++folderScanGeneration
        fileError = null
        fileStatus = "正在扫描文件夹…"
        Thread {
            val files = try {
                collectTreeFiles(treeUri, MAX_QUEUE_FILES)
            } catch (t: Throwable) {
                Log.w(TAG, "扫描文件夹失败", t)
                emptyList()
            }
            mainHandler.post {
                if (generation != folderScanGeneration) return@post
                fileScanning = false
                if (session == null || screen != MzScreen.Session) {
                    fileStatus = ""
                    return@post
                }
                if (files.isEmpty()) {
                    fileStatus = "文件夹中没有可发送的文件"
                    showToast("文件夹中没有可发送的文件")
                } else {
                    showToast("已加入 ${files.size} 个文件")
                    sendPickedFiles(files)
                }
            }
        }.start()
    }

    private fun collectTreeFiles(treeUri: Uri, limit: Int): List<Uri> {
        val resolver = appContext?.contentResolver ?: return emptyList()
        val result = mutableListOf<Uri>()
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        fun walk(documentId: String) {
            if (result.size >= limit) return
            val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, documentId)
            resolver.query(
                childrenUri,
                arrayOf(
                    DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_MIME_TYPE,
                ),
                null,
                null,
                null,
            )?.use { cursor ->
                while (cursor.moveToNext() && result.size < limit) {
                    val id = cursor.getString(0) ?: continue
                    val name = cursor.getString(1) ?: continue
                    val mime = cursor.getString(2) ?: ""
                    if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                        walk(id)
                    } else if (name.isNotBlank()) {
                        result.add(DocumentsContract.buildDocumentUriUsingTree(treeUri, id))
                    }
                }
            }
        }
        walk(rootId)
        return result
    }

    private fun startNextQueuedFile() {
        if (pendingFiles.isEmpty()) {
            fileQueueCount = 0
            return
        }
        val uri = pendingFiles.removeFirst()
        fileQueueCount = pendingFiles.size
        prepareFileSend(uri)
    }

    /** 当前文件结束（成功/失败/被拒）后清理单文件状态，并排队发送下一个。 */
    private fun finishCurrentFileAndContinue() {
        pendingFileUri = null
        pendingFileId = null
        fileSendThread = null
        fileSending = false
        if (pendingFiles.isEmpty()) {
            fileQueueCount = 0
            return
        }
        if (session == null || reconnecting || screen != MzScreen.Session) {
            pendingFiles.clear()
            fileQueueCount = 0
            return
        }
        fileStatus = "$fileStatus；准备下一个文件…"
        mainHandler.postDelayed({
            if (pendingFiles.isNotEmpty() && !fileSending && !reconnecting &&
                session != null && screen == MzScreen.Session
            ) {
                startNextQueuedFile()
            }
        }, 350L)
    }

    private fun prepareFileSend(uri: Uri) {
        val active = session ?: run {
            pendingFiles.clear()
            fileQueueCount = 0
            return
        }
        val id = UUID.randomUUID().toString()
        pendingFileUri = uri
        pendingFileId = id
        fileCancelRequested = false
        fileError = null
        fileName = ""
        fileSize = 0L
        fileSent = 0L
        fileSpeedBps = 0L
        fileEtaSeconds = -1L
        fileSending = true
        fileStatus = "正在读取文件并计算 SHA-256…"
        fileSendThread = Thread {
            try {
                val meta = queryFileMeta(uri) ?: throw IllegalStateException("无法读取文件信息")
                if (meta.second <= 0) throw IllegalStateException("空文件或无法获取文件大小")
                val digest = sha256OfUri(uri)
                mainHandler.post {
                    if (pendingFileId != id) return@post
                    fileName = meta.first
                    fileSize = meta.second
                    fileStatus = "等待接收端确认…"
                    active.sendFileOffer(id, meta.first, meta.second, digest)
                }
            } catch (t: Throwable) {
                Log.w(TAG, "准备文件发送失败", t)
                mainHandler.post {
                    if (pendingFileId != id) return@post
                    fileSending = false
                    fileError = t.message ?: "准备文件失败"
                    fileStatus = "准备文件失败"
                    finishCurrentFileAndContinue()
                }
            }
        }.also { it.start() }
    }

    /** 接收端接受文件后，从 offset 开始按 64KB 分块发送。 */
    private fun startFileSender(active: RemoteSession, id: String, offset: Long) {
        val uri = pendingFileUri ?: return
        val total = fileSize
        fileSendThread?.interrupt()
        fileSendThread = Thread {
            try {
                val input = openPickedInput(uri)
                    ?: throw IllegalStateException("无法打开文件输入流")
                input.use { stream ->
                    var skipped = offset
                    while (skipped > 0 && !fileCancelRequested) {
                        val step = stream.skip(skipped)
                        if (step > 0) {
                            skipped -= step
                        } else if (stream.read() < 0) {
                            break
                        } else {
                            skipped -= 1
                        }
                    }
                    var seq = (offset / FILE_CHUNK_SIZE).toInt()
                    var sent = offset
                    val speedStartedAt = System.currentTimeMillis()
                    val speedStartedSent = sent
                    var lastUpdate = 0L
                    val buffer = ByteArray(FILE_CHUNK_SIZE.toInt())
                    while (!fileCancelRequested) {
                        val read = stream.read(buffer)
                        if (read < 0) break
                        val payload = if (read == buffer.size) buffer else buffer.copyOf(read)
                        var attempts = 0
                        while (!fileCancelRequested) {
                            if (active.sendFileChunk(id, seq, payload)) break
                            attempts += 1
                            if (attempts > 750) {
                                throw IllegalStateException("文件通道发送超时")
                            }
                            Thread.sleep(20)
                        }
                        if (fileCancelRequested) break
                        sent += read
                        seq += 1
                        val now = System.currentTimeMillis()
                        if (now - lastUpdate > 150) {
                            lastUpdate = now
                            val snapshot = sent
                            val elapsedMs = (now - speedStartedAt).coerceAtLeast(1)
                            val speed = (snapshot - speedStartedSent) * 1000 / elapsedMs
                            val eta = if (speed > 0) {
                                (total - snapshot).coerceAtLeast(0) / speed
                            } else {
                                -1
                            }
                            mainHandler.post {
                                if (pendingFileId == id) {
                                    fileSent = snapshot
                                    fileSpeedBps = speed
                                    fileEtaSeconds = eta
                                }
                            }
                        }
                    }
                    if (fileCancelRequested) {
                        active.sendFileCancel(id)
                        mainHandler.post {
                            if (pendingFileId == id) {
                                fileSending = false
                                fileStatus = "已取消（接收端保留断点）"
                            }
                        }
                        return@use
                    }
                    if (sent < total) {
                        throw IllegalStateException("文件读取提前结束（已发送 $sent / $total 字节）")
                    }
                    active.sendFileComplete(id)
                    mainHandler.post {
                        if (pendingFileId == id) fileStatus = "等待接收端校验…"
                    }
                }
            } catch (t: Throwable) {
                Log.w(TAG, "发送文件失败", t)
                mainHandler.post {
                    if (pendingFileId == id) {
                        fileSending = false
                        fileError = t.message ?: "发送文件失败"
                        fileStatus = "发送失败"
                        finishCurrentFileAndContinue()
                    }
                }
            }
        }.also { it.start() }
    }

    fun cancelFileSend() {
        if (!fileSending) return
        pendingFiles.clear()
        fileQueueCount = 0
        fileCancelRequested = true
        pendingFileId?.let { session?.sendFileCancel(it) }
        pendingFileUri = null
        pendingFileId = null
        fileSending = false
        fileSpeedBps = 0L
        fileEtaSeconds = -1L
        fileStatus = "已取消（接收端保留断点）"
    }

    private fun translateFileReason(reason: String): String = when (reason) {
        "busy" -> "接收端正在接收另一个文件"
        "too_large" -> "文件超过接收端大小限制"
        "destination_exists" -> "目标目录已有同名但内容不同的文件"
        "invalid_name" -> "文件名不合法"
        "invalid_hash" -> "SHA-256 不合法"
        "invalid_id" -> "传输 ID 不合法"
        "insufficient_space" -> "接收端磁盘空间不足"
        "user_rejected" -> "接收端用户拒绝"
        "file_transfer_disabled" -> "接收端未启用文件接收"
        "hash_mismatch" -> "接收端 SHA-256 校验失败"
        "size_mismatch" -> "文件大小不一致"
        "sequence_error" -> "分块顺序错误"
        "io_error" -> "接收端写入文件失败"
        else -> reason.ifBlank { "未知错误" }
    }

    private fun queryFileMeta(uri: Uri): Pair<String, Long>? {
        val resolver = appContext?.contentResolver ?: return null
        if (uri.scheme == "file") {
            val file = uri.path?.let(::File)
            if (file != null && file.isFile) return file.name to file.length()
        }
        var name = uri.lastPathSegment?.substringAfterLast('/') ?: "文件"
        var size = -1L
        resolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
            null,
            null,
            null,
        )?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nameIndex = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (nameIndex >= 0) {
                    cursor.getString(nameIndex)?.takeIf { it.isNotBlank() }?.let { name = it }
                }
                val sizeIndex = cursor.getColumnIndex(OpenableColumns.SIZE)
                if (sizeIndex >= 0 && !cursor.isNull(sizeIndex)) size = cursor.getLong(sizeIndex)
            }
        }
        if (size <= 0) {
            try {
                resolver.openAssetFileDescriptor(uri, "r")?.use { fd ->
                    if (fd.length > 0) size = fd.length
                }
            } catch (_: Throwable) {
            }
        }
        return if (name.isNotBlank()) name to size else null
    }

    private fun sha256OfUri(uri: Uri): String {
        val digest = MessageDigest.getInstance("SHA-256")
        openPickedInput(uri)?.use { input ->
            val buffer = ByteArray(128 * 1024)
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                if (read > 0) digest.update(buffer, 0, read)
            }
        } ?: throw IllegalStateException("无法读取文件内容")
        return digest.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }

    private fun openPickedInput(uri: Uri): InputStream? {
        if (uri.scheme == "file") {
            return uri.path?.let { file -> runCatching { File(file).inputStream() }.getOrNull() }
        }
        return appContext?.contentResolver?.openInputStream(uri)
    }

    /** 触屏模式：在归一化坐标处按下 Windows 触摸触点（当前只使用触点 0）。 */
    fun sendTouchDown(x: Float, y: Float) {
        if (watchOnly) return
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        if (touchDown) return
        touchDown = true
        session?.sendTouch(0, "down", nx, ny)
    }

    /** 触屏模式：移动当前触摸触点。 */
    fun sendTouchMove(x: Float, y: Float) {
        if (watchOnly) return
        if (!touchDown) return
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        session?.sendTouch(0, "move", nx, ny)
    }

    /** 触屏模式：抬起当前触摸触点。 */
    fun sendTouchUp(x: Float, y: Float) {
        if (watchOnly) return
        if (!touchDown) return
        touchDown = false
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        session?.sendTouch(0, "up", nx, ny)
    }

    /** 触屏模式：取消当前触摸（例如第二个手指进入双指缩放）。 */
    fun sendTouchCancel() {
        if (watchOnly) return
        if (!touchDown) return
        touchDown = false
        session?.sendTouch(0, "cancel", cursorX, cursorY)
    }

    /** 外接鼠标按键按下/抬起（1 左键、2 中键、3 右键、4 后退、5 前进；位置由 sendMouseMove 定位）。 */
    fun sendMouseButton(button: Int, down: Boolean) {
        if (watchOnly) return
        session?.sendMouseButton(button, down)
    }

    /** 长按进入拖拽：在触点按下鼠标左键并保持。 */
    fun startDrag(x: Float, y: Float) {
        if (watchOnly) return
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        dragActive = true
        val active = session ?: return
        active.sendMouseMove(nx, ny)
        active.sendMouseButton(1, true)
    }

    /** 拖拽中移动手指：仅移动光标，左键保持按下。 */
    fun dragTo(x: Float, y: Float) {
        if (watchOnly) return
        if (!dragActive) return
        val nx = x.coerceIn(0f, 1f)
        val ny = y.coerceIn(0f, 1f)
        cursorX = nx
        cursorY = ny
        session?.sendMouseMove(nx, ny)
    }

    /** 结束拖拽：抬起鼠标左键。 */
    fun endDrag() {
        if (watchOnly) return
        if (!dragActive) return
        dragActive = false
        session?.sendMouseButton(1, false)
    }

    /** 发送滚轮事件（双指滚动/外接鼠标滚轮使用）；dy > 0 向上，单位格。 */
    fun sendWheel(dx: Double, dy: Double) {
        if (watchOnly) return
        if (dx == 0.0 && dy == 0.0) return
        session?.sendWheel(dx, dy)
    }

    /** 双指滚轮的基础步长按用户设置的滚动速度缩放。 */
    fun scrollStepPx(basePx: Float): Float =
        basePx * scrollSensitivity.coerceIn(0.5f, 2f)

    /** 转发系统滚轮事件到当前会话（dx > 0 向右、dy > 0 向上）；非会话状态返回 false。 */
    fun handleSystemScroll(dx: Float, dy: Float): Boolean {
        if (screen != MzScreen.Session || session == null) return false
        if (dx == 0f && dy == 0f) return false
        sendWheel(dx.toDouble(), dy.toDouble())
        return true
    }

    /** 把当前画质档位下发到已连接的被控端。 */
    private fun applyStreamConfig() {
        val preset = streamPreset(quality)
        session?.sendConfig(preset.fps, preset.width, preset.jpegQuality)
    }

    /** 设置画质档位；会话进行中立即下发到被控端。 */
    fun selectQuality(key: String) {
        quality = key
        val preset = streamPreset(key)
        val active = session ?: return
        active.sendConfig(preset.fps, preset.width, preset.jpegQuality)
        showToast("画质：${preset.label} · ${preset.width} 宽 · ${preset.fps} fps")
    }

    /** 会话中点击 HUD 循环切换画质档位：自动 → 高清 → 流畅。 */
    fun cycleQuality() {
        val next = when (quality) {
            "auto" -> "hd"
            "hd" -> "smooth"
            else -> "auto"
        }
        selectQuality(next)
    }

    fun toggleMod(mod: String) {
        if (mods.contains(mod)) mods.remove(mod) else mods.add(mod)
    }

    fun sendKey(key: String) {
        if (watchOnly) return
        if (key == "Shift") {
            shiftOn = !shiftOn
            showToast(if (shiftOn) "Shift 已开启" else "Shift 已关闭")
            return
        }
        val combo = if (mods.isNotEmpty()) mods.joinToString(" + ") + " + " else ""
        showToast("发送按键：$combo$key")
        val active = session
        if (active != null) {
            val modifierSyms = mods.mapNotNull { Keysyms.modifiers[it] }
            var keysym = Keysyms.forVirtualKey(key)
            if (keysym != null) {
                if (shiftOn && keysym in 'a'.code..'z'.code) {
                    keysym -= 32
                }
                modifierSyms.forEach { active.sendKey(it, true) }
                active.sendKey(keysym, true)
                active.sendKey(keysym, false)
                modifierSyms.reversed().forEach { active.sendKey(it, false) }
            }
            if (shiftOn) shiftOn = false
        }
        if (mods.isNotEmpty()) mods.clear()
    }

    companion object {
        private const val TAG = "MzRemote"
        const val MAX_RECONNECT_ATTEMPTS = 3

        /** 快速重连 3 次后进入离线等待，间隔 10s 起、最多 30s。 */
        internal fun reconnectDelayMs(attempt: Int, waitingForHost: Boolean): Long =
            if (waitingForHost) {
                (10_000L + 5_000L * (attempt - MAX_RECONNECT_ATTEMPTS - 1).coerceAtLeast(0))
                    .coerceAtMost(30_000L)
            } else {
                minOf(1_500L * attempt, 5_000L)
            }
        private const val CLIPBOARD_MAX_CHARS = 8000
        private const val CLIPBOARD_IMAGE_MAX_BYTES = 160 * 1024
        private const val CLIPBOARD_IMAGE_MAX_WIDTH = 1280
        private const val MAX_QUEUE_FILES = 100
        const val DEFAULT_DEVICE_NAME = "被控电脑"
        const val MAX_CONNECTION_CODE_LENGTH = 512
        private const val TERMINAL_MAX_CHARS = 80_000
        private const val FILE_CHUNK_SIZE = 64L * 1024L
        private const val PERMANENT_CODE_PREFIX = "MZP1."

        /** 连接码：6 位临时数字码，或 MZP1. 开头、携带设备信息的 base64url 加密长令牌。 */
        fun isValidConnectionCode(code: String): Boolean {
            if (code.matches(Regex("\\d{6}"))) return true
            if (code.length > MAX_CONNECTION_CODE_LENGTH || !code.startsWith(PERMANENT_CODE_PREFIX)) {
                return false
            }
            val payload = code.substring(PERMANENT_CODE_PREFIX.length)
            // 与 Rust 端一致：密文最短 nonce(12)+version(1)+issued_at(8)+id_len(1)+id(>=1)+name_len(2)+secret(16)+tag(16)=57 字节，
            // base64url 无填充至少 76 个字符。
            return payload.length >= 76 && payload.matches(Regex("[A-Za-z0-9_-]+"))
        }
    }
}

/**
 * 会话页挂载期间接收 MainActivity 转发的系统滚轮事件（外接鼠标/触控板 ACTION_SCROLL），
 * 离开会话页时清空。
 */
object RemoteScrollBridge {
    @Volatile
    var onScroll: ((dx: Float, dy: Float) -> Boolean)? = null
}
