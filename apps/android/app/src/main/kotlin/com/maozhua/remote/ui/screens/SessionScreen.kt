package com.maozhua.remote.ui.screens

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.util.Log
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.Mouse
import androidx.compose.material.icons.outlined.PowerSettingsNew
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.isBackPressed
import androidx.compose.ui.input.pointer.isForwardPressed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.maozhua.remote.state.AppState
import com.maozhua.remote.state.InputMode
import com.maozhua.remote.state.RemoteScrollBridge
import com.maozhua.remote.ui.components.MzTextButton
import com.maozhua.remote.ui.components.RealDesktopView
import com.maozhua.remote.ui.theme.MzColors
import com.maozhua.remote.ui.theme.MzType
import org.webrtc.EglBase
import org.webrtc.RendererCommon
import org.webrtc.SurfaceViewRenderer
import org.webrtc.VideoTrack
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.abs
import java.util.Locale

private val modKeys = listOf("Ctrl", "Alt", "Del", "Win", "Tab", "Esc")

/**
 * 双指手势：捏合=本地缩放；已放大时双指拖动=平移；未放大时上下滑动=滚轮。
 *
 * 鼠标模式与触屏模式共用；调用时传入第二指按下瞬间两指的位置。
 */
private suspend fun AwaitPointerEventScope.twoFingerGesture(
    state: AppState,
    size: IntSize,
    slop: Float,
    scrollStep: Float,
    first: Offset,
    second: Offset,
) {
    var accum = 0f
    var lastY = (first.y + second.y) / 2f
    var lastDistance = (first - second).getDistance()
    var lastCentroid = Offset((first.x + second.x) / 2f, (first.y + second.y) / 2f)
    var pinchMode = false
    var zoomChanged = false
    while (true) {
        val event = awaitPointerEvent()
        val pressed = event.changes.filter { it.pressed }
        if (pressed.size < 2) break
        val p0 = pressed[0].position
        val p1 = pressed[1].position
        val distance = (p0 - p1).getDistance()
        val centroid = Offset((p0.x + p1.x) / 2f, (p0.y + p1.y) / 2f)
        if (!pinchMode && lastDistance > 0f && abs(distance - lastDistance) > slop) {
            pinchMode = true
        }
        if (pinchMode) {
            if (lastDistance > 0f && distance > 0f) {
                state.zoomAt(distance / lastDistance, centroid.x / size.width, centroid.y / size.height)
                zoomChanged = true
            }
        } else if (state.zoom > 1.001f) {
            state.panBy(
                (centroid.x - lastCentroid.x) / size.width,
                (centroid.y - lastCentroid.y) / size.height,
            )
        } else {
            accum += centroid.y - lastY
            lastY = centroid.y
            val notches = (accum / scrollStep).toInt()
            if (notches != 0) {
                accum -= notches * scrollStep
                state.sendWheel(0.0, notches.toDouble())
            }
        }
        lastDistance = distance
        lastCentroid = centroid
        event.changes.forEach { it.consume() }
    }
    if (zoomChanged || pinchMode) {
        state.showToast(
            if (state.zoom <= 1.001f) "画面缩放已还原"
            else "画面缩放 ${"%.1f".format(state.zoom)}×",
        )
    }
}

/**
 * 远程会话页：连接后直接进入横屏沉浸式全屏，整个远端画面就是触控区域。
 *
 * 鼠标模式（触控板式，不把手指位置当作绝对坐标）：
 * - 单指滑动：按相对位移移动远端光标（轻度加速）；
 * - 轻点：当前光标处左键单击；双击：两次快速左键点击；
 * - 长按震动后直接松开：当前光标处右键单击；
 * - 长按震动后再滑动：在当前光标处按住左键拖动，松开抬起；
 * - 双指上下滑动：远端滚轮；双指捏合：本地缩放画面（1×–4×），放大后双指拖动平移；
 * - 外接鼠标：悬停移动远端光标，左键/右键/中键/后退/前进按键与滚轮直接转发（不走触摸长按识别）；
 * - 左键/右键/键盘/修饰键：底部悬浮控制栏（作为备用入口与组合键）。
 *
 * 触屏模式：单指按下/移动/抬起以 Windows 触摸事件注入（当前实现见下方分支）。
 */
@Composable
fun SessionScreen(state: AppState) {
    val context = LocalContext.current
    val view = LocalView.current
    val activity = remember(context) { context.findActivity() }

    // 系统滚轮事件由 MainActivity 转发（当前环境 Compose 的 Scroll 指针事件未送达 pointerInput）
    DisposableEffect(state) {
        RemoteScrollBridge.onScroll = { dx, dy -> state.handleSystemScroll(dx, dy) }
        onDispose { RemoteScrollBridge.onScroll = null }
    }

    // 会话期间保持屏幕常亮（可在「我的」关闭）
    DisposableEffect(state.keepAwake) {
        val window = activity?.window
        if (state.keepAwake) {
            window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        onDispose {
            window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    // 进入会话：隐藏系统栏并切到横屏，贴合宽屏桌面；退出时恢复竖屏与系统栏。
    DisposableEffect(Unit) {
        val window = activity?.window
        val controller = if (window != null) WindowCompat.getInsetsController(window, view) else null
        controller?.apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        onDispose {
            controller?.show(WindowInsetsCompat.Type.systemBars())
            activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }

    BackHandler { state.backToHome() }

    // 手势提示：首次进入显示 6 秒
    var showHint by remember { mutableStateOf(true) }
    LaunchedEffect(state.inputMode) {
        showHint = true
        delay(6000)
        showHint = false
    }

    fun vibrateOnce() {
        try {
            val vibrator: Vibrator? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val manager = context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
                manager?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
            }
            if (vibrator?.hasVibrator() == true) {
                vibrator.vibrate(VibrationEffect.createOneShot(28, VibrationEffect.DEFAULT_AMPLITUDE))
            }
        } catch (_: Throwable) {
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        // 远端画面按比例尽量铺满整块屏幕，触控坐标按画面实际显示区域归一化
        BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
            val ratio = if (state.remoteWidth > 0 && state.remoteHeight > 0) {
                state.remoteWidth.toFloat() / state.remoteHeight.toFloat()
            } else {
                16f / 9f
            }
            val fitsByHeight = maxWidth / maxHeight > ratio
            val sized = if (fitsByHeight) {
                Modifier.fillMaxHeight().aspectRatio(ratio)
            } else {
                Modifier.fillMaxWidth().aspectRatio(ratio)
            }
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Box(modifier = sized, contentAlignment = Alignment.Center) {
                val videoTrack = state.videoTrack
                val eglBase = if (videoTrack != null) state.ensureVideoEglBase() else null
                if (videoTrack != null && eglBase != null) {
                    RemoteVideoSurface(
                        state = state,
                        track = videoTrack,
                        eglBase = eglBase,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
                RealDesktopView(
                    state = state,
                    overlayOnly = state.videoActive,
                    modifier = Modifier
                        .fillMaxSize()
                        // 外接鼠标：悬停移动与左/右/中/后退/前进按键（滚轮由 MainActivity 经 RemoteScrollBridge 转发）
                        .pointerInput(Unit) {
                            awaitPointerEventScope {
                                var prevPrimary = false
                                var prevSecondary = false
                                var prevTertiary = false
                                var prevBack = false
                                var prevForward = false
                                var lastHoverAt = 0L
                                var lastHoverPos: Offset? = null

                                fun emitMouseButton(button: Int, was: Boolean, now: Boolean, nx: Float, ny: Float) {
                                    if (was == now) return
                                    state.sendMouseMove(nx, ny)
                                    state.sendMouseButton(button, now)
                                }

                                while (true) {
                                    val event = awaitPointerEvent()
                                    val mouseChange = event.changes.firstOrNull { it.type == PointerType.Mouse }
                                        ?: continue
                                    val (nx, ny) = state.displayToRemote(
                                        mouseChange.position.x / size.width,
                                        mouseChange.position.y / size.height,
                                    )
                                    when (event.type) {
                                        PointerEventType.Press, PointerEventType.Release -> {
                                            val primary = event.buttons.isPrimaryPressed
                                            val secondary = event.buttons.isSecondaryPressed
                                            val tertiary = event.buttons.isTertiaryPressed
                                            val back = event.buttons.isBackPressed
                                            val forward = event.buttons.isForwardPressed
                                            emitMouseButton(1, prevPrimary, primary, nx, ny)
                                            emitMouseButton(3, prevSecondary, secondary, nx, ny)
                                            emitMouseButton(2, prevTertiary, tertiary, nx, ny)
                                            emitMouseButton(4, prevBack, back, nx, ny)
                                            emitMouseButton(5, prevForward, forward, nx, ny)
                                            prevPrimary = primary
                                            prevSecondary = secondary
                                            prevTertiary = tertiary
                                            prevBack = back
                                            prevForward = forward
                                            mouseChange.consume()
                                        }
                                        PointerEventType.Move, PointerEventType.Enter -> {
                                            val now = System.nanoTime() / 1_000_000
                                            val moved = lastHoverPos
                                                ?.let { (mouseChange.position - it).getDistance() }
                                                ?: Float.MAX_VALUE
                                            val held = event.buttons.isPrimaryPressed ||
                                                event.buttons.isSecondaryPressed ||
                                                event.buttons.isTertiaryPressed ||
                                                event.buttons.isBackPressed ||
                                                event.buttons.isForwardPressed
                                            // 悬停移动限频约 100Hz；按住拖动时每次移动都发送
                                            if (held || now - lastHoverAt >= 10L || moved >= 12f) {
                                                lastHoverAt = now
                                                lastHoverPos = mouseChange.position
                                                state.sendMouseMove(nx, ny)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // 鼠标模式（触控板）：滑动=相对移动光标；轻点=左键；双击=双击；
                        // 长按震动后松手=右键；长按震动后滑动=左键拖拽；双指上下滑动=滚轮
                        .pointerInput(state.inputMode) {
                            val slop = viewConfiguration.touchSlop
                            fun normalize(p: Offset): Pair<Float, Float> =
                                state.displayToRemote(p.x / size.width, p.y / size.height)

                            if (state.inputMode == InputMode.Touch) {
                                // 触屏模式：单指触摸按下/移动/抬起直接注入 Windows 触摸屏；
                                // 第二指按下时取消远端触点，并复用本地双指缩放/滚动。
                                awaitEachGesture {
                                    val down = awaitFirstDown(requireUnconsumed = false)
                                    if (down.type == PointerType.Mouse) return@awaitEachGesture
                                    val pointerId = down.id
                                    var lastPos = down.position
                                    val (dnx, dny) = normalize(lastPos)
                                    state.sendTouchDown(dnx, dny)
                                    while (true) {
                                        val event = awaitPointerEvent()
                                        val pressed = event.changes.filter {
                                            it.pressed && it.type != PointerType.Mouse
                                        }
                                        if (pressed.size >= 2) {
                                            state.sendTouchCancel()
                                            twoFingerGesture(
                                                state,
                                                size,
                                                slop,
                                    state.scrollStepPx(22.dp.toPx()),
                                                pressed[0].position,
                                                pressed[1].position,
                                            )
                                            break
                                        }
                                        val change = event.changes.firstOrNull { it.id == pointerId }
                                        if (change == null) {
                                            state.sendTouchCancel()
                                            break
                                        }
                                        if (!change.pressed) {
                                            val (ux, uy) = normalize(change.position)
                                            state.sendTouchUp(ux, uy)
                                            change.consume()
                                            break
                                        }
                                        if (change.position != lastPos) {
                                            lastPos = change.position
                                            val (mx, my) = normalize(lastPos)
                                            state.sendTouchMove(mx, my)
                                            change.consume()
                                        }
                                    }
                                }
                            } else awaitEachGesture {
                                val down = awaitFirstDown(requireUnconsumed = false)
                                // 外接鼠标按键由上方指针循环单独处理，不进入触控板手势。
                                if (down.type == PointerType.Mouse) return@awaitEachGesture
                                val downPos = down.position
                                val pointerId = down.id
                                var lastPos = downPos
                                var tapped = false
                                var sliding = false
                                var twoFingerA: Offset? = null
                                var twoFingerB: Offset? = null

                                val endedBeforeLongPress = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                                    while (true) {
                                        val event = awaitPointerEvent()
                                        val change = event.changes.firstOrNull { it.id == pointerId }
                                        if (change == null) break
                                        val pressed = event.changes.filter { it.pressed }
                                        if (pressed.size >= 2) {
                                            twoFingerA = pressed[0].position
                                            twoFingerB = pressed[1].position
                                            break
                                        }
                                        if (!change.pressed) {
                                            tapped = true
                                            break
                                        }
                                        if ((change.position - downPos).getDistance() > slop) {
                                            sliding = true
                                            val delta = change.position - downPos
                                            lastPos = change.position
                                            state.moveCursorBy(delta.x / size.width, delta.y / size.height)
                                            change.consume()
                                            break
                                        }
                                    }
                                    true
                                }

                                if (endedBeforeLongPress != null) {
                                    val a = twoFingerA
                                    val b = twoFingerB
                                    if (a != null && b != null) {
                                        twoFingerGesture(
                                            state,
                                            size,
                                            slop,
                                            state.scrollStepPx(22.dp.toPx()),
                                            a,
                                            b,
                                        )
                                        return@awaitEachGesture
                                    }
                                    if (sliding) {
                                        while (true) {
                                            val event = awaitPointerEvent()
                                            val change = event.changes.firstOrNull { it.id == pointerId } ?: break
                                            if (!change.pressed) break
                                            if (change.position != lastPos) {
                                                val delta = change.position - lastPos
                                                lastPos = change.position
                                                state.moveCursorBy(delta.x / size.width, delta.y / size.height)
                                                change.consume()
                                            }
                                        }
                                    } else if (tapped) {
                                        // 触控板轻点：在光标当前位置左键单击；双击由两次轻点组成。
                                        state.sendClickAtCursor(1)
                                    }
                                    return@awaitEachGesture
                                }

                                // 长按达到阈值：震动提示；此时不动光标，也不按键。
                                vibrateOnce()
                                var dragged = false
                                var releasedWithoutDrag = false
                                try {
                                    while (true) {
                                        val event = awaitPointerEvent()
                                        val change = event.changes.firstOrNull { it.id == pointerId } ?: break
                                        if (!change.pressed) {
                                            releasedWithoutDrag = !dragged
                                            break
                                        }
                                        if (dragged) {
                                            if (change.position != lastPos) {
                                                val delta = change.position - lastPos
                                                lastPos = change.position
                                                state.moveCursorBy(delta.x / size.width, delta.y / size.height)
                                                change.consume()
                                            }
                                        } else if ((change.position - downPos).getDistance() > slop) {
                                            // 长按后再滑动：在当前光标处按住左键，滑动期间相对移光标。
                                            dragged = true
                                            releasedWithoutDrag = false
                                            lastPos = change.position
                                            state.beginDragAtCursor()
                                            change.consume()
                                        }
                                    }
                                } finally {
                                    if (dragged) state.endDrag()
                                }
                                if (releasedWithoutDrag && !dragged) {
                                    // 长按震动后未滑动直接松开：在光标当前位置右键单击。
                                    state.sendClickAtCursor(3)
                                    state.showToast("已发送鼠标右键")
                                }
                            }
                        },
                )
                }
            }
        }

        // 断线自动重连提示（保持在会话页，重连成功后自动消失）
        if (state.reconnecting) {
            Column(
                modifier = Modifier
                    .align(Alignment.Center)
                    .clip(RoundedCornerShape(14.dp))
                    .background(Color(0xE60A0F18))
                    .border(1.dp, MzColors.Line, RoundedCornerShape(14.dp))
                    .padding(horizontal = 22.dp, vertical = 14.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                CircularProgressIndicator(
                    color = MzColors.Accent,
                    strokeWidth = 2.dp,
                    modifier = Modifier.size(22.dp),
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    if (state.waitingForHost) {
                        "被控端离线，等待上线…（第 ${state.reconnectAttempt} 次尝试）"
                    } else {
                        "连接中断，正在重连（${state.reconnectAttempt}/${AppState.MAX_RECONNECT_ATTEMPTS}）…"
                    },
                    color = Color(0xFFD9E2F0),
                    fontSize = 11.sp,
                )
                if (state.waitingForHost) {
                    Spacer(Modifier.height(6.dp))
                    MzTextButton("取消等待", onClick = { state.cancelWaitingForHost() })
                }
            }
        }

        // 左上角真实画面信息（独立覆盖层，可折叠以露出远端窗口顶部菜单）
        if (state.hudCollapsed) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .padding(8.dp)
                    .clip(RoundedCornerShape(7.dp))
                    .background(Color(0xFF060A11).copy(alpha = 0.78f))
                    .border(1.dp, MzColors.Line, RoundedCornerShape(7.dp))
                    .clickable { state.hudCollapsed = false }
                    .padding(horizontal = 8.dp, vertical = 4.dp),
            ) {
                Text(
                    "▾ 状态",
                    style = MzType.mono(size = 9, color = Color(0xFFB8F5E4)),
                )
            }
        } else {
            Row(
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .padding(8.dp)
                    .clip(RoundedCornerShape(7.dp))
                    .background(Color(0xFF060A11).copy(alpha = 0.78f))
                    .border(1.dp, MzColors.Line, RoundedCornerShape(7.dp)),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .clickable { state.cycleQuality() }
                        .padding(start = 8.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
                ) {
                    Text(
                        "${state.deviceName} · ${state.remoteWidth}×${state.remoteHeight} · " +
                            "${state.fps.toInt()} fps · ${state.bitrateKbps} kbps · " +
                            "${state.rttMs} ms" +
                            (if (state.zoom > 1.001f) " · 缩放 ${"%.1f".format(state.zoom)}×" else "") +
                            (if (state.videoActive) " · H.264 视频" else " · 真实画面") +
                            "（点此切画质）",
                        style = MzType.mono(size = 9, color = Color(0xFFB8F5E4)),
                    )
                }
                Box(
                    modifier = Modifier
                        .clickable { state.hudCollapsed = true }
                        .padding(horizontal = 6.dp, vertical = 4.dp),
                ) {
                    Text("−", style = MzType.mono(size = 11, color = MzColors.Muted))
                }
            }
        }

        // 顶部手势提示（短暂显示）
        if (showHint && !state.keyboardVisible && !state.watchOnly) {
            Row(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .padding(top = 46.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(Color(0xCC060A11))
                    .border(1.dp, MzColors.Line, RoundedCornerShape(10.dp))
                    .padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    Icons.Outlined.TouchApp,
                    contentDescription = null,
                    tint = MzColors.Accent2,
                    modifier = Modifier.size(13.dp),
                )
                Spacer(Modifier.width(6.dp))
                Text(
                    if (state.inputMode == InputMode.Touch) {
                        "触屏模式：单指直接触摸 Windows · 双指滑动滚轮 · 双指捏合缩放"
                    } else {
                        "鼠标模式（触控板）：滑动移光标 · 轻点左键 · 双击双击 · 长按松手右键 · 长按滑动拖拽 · 双指滚轮/捏合缩放"
                    },
                    color = Color(0xFFD9E2F0),
                    fontSize = 10.sp,
                )
            }
        }

        if (state.watchOnly) {
            Row(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .padding(top = 46.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(Color(0xCC3A1F13))
                    .border(1.dp, Color(0x66FFB26B), RoundedCornerShape(10.dp))
                    .padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "仅观看模式 · 远端输入已暂停",
                    color = Color(0xFFFFD0B5),
                    fontSize = 10.sp,
                )
            }
        }

        // 底部悬浮操作栏
        SessionDock(
            state = state,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = 8.dp),
        )

        // 虚拟键盘（横屏时限制宽度，避免按键过宽）
        AnimatedVisibility(
            visible = state.keyboardVisible,
            enter = slideInVertically(initialOffsetY = { it }),
            exit = slideOutVertically(targetOffsetY = { it }),
            modifier = Modifier.align(Alignment.BottomCenter),
        ) {
            Box(modifier = Modifier.fillMaxWidth(), contentAlignment = Alignment.BottomCenter) {
                VirtualKeyboard(
                    state = state,
                    modifier = Modifier
                        .widthIn(max = 760.dp)
                        .fillMaxWidth(),
                )
            }
        }

        if (state.terminalVisible) {
            TerminalOverlay(state)
        }
        if (state.filePanelVisible) {
            FileTransferOverlay(state)
        }
        if (state.monitorPanelVisible) {
            MonitorOverlay(state)
        }
        if (state.windowPanelVisible) {
            WindowOverlay(state)
        }
    }
}

/** H.264 视频轨渲染层：底层 SurfaceViewRenderer 渲染远端视频，首帧渲染后隐藏 JPEG 回退画面。 */
@Composable
private fun RemoteVideoSurface(
    state: AppState,
    track: VideoTrack,
    eglBase: EglBase,
    modifier: Modifier = Modifier,
) {
    var attachedTrack by remember { mutableStateOf<VideoTrack?>(null) }
    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            SurfaceViewRenderer(ctx).apply {
                init(
                    eglBase.eglBaseContext,
                    object : RendererCommon.RendererEvents {
                        override fun onFirstFrameRendered() {
                            Handler(Looper.getMainLooper()).post { state.onVideoFirstFrame() }
                        }

                        override fun onFrameResolutionChanged(width: Int, height: Int, rotation: Int) {}
                    },
                )
                setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FIT)
                setMirror(false)
                setEnableHardwareScaler(true)
            }
        },
        update = { renderer ->
            if (attachedTrack !== track) {
                try {
                    attachedTrack?.removeSink(renderer)
                    track.addSink(renderer)
                    attachedTrack = track
                } catch (err: IllegalStateException) {
                    // 会话重建时 Compose 可能拿到已被 WebRTC 释放的旧 VideoTrack。
                    Log.w("MzRemote", "视频轨已释放，跳过绑定", err)
                    attachedTrack = null
                }
            }
        },
        onRelease = { renderer ->
            try {
                attachedTrack?.removeSink(renderer)
            } catch (err: IllegalStateException) {
                Log.w("MzRemote", "视频轨已释放，跳过解绑", err)
            }
            attachedTrack = null
            renderer.release()
        },
    )
}

private fun Context.findActivity(): Activity? {
    var ctx: Context? = this
    while (ctx is ContextWrapper) {
        if (ctx is Activity) return ctx
        ctx = ctx.baseContext
    }
    return ctx as? Activity
}

@Composable
private fun SessionDock(state: AppState, modifier: Modifier = Modifier) {
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .background(Color(0xE60A0F18))
            .border(1.dp, MzColors.Line, RoundedCornerShape(14.dp))
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        InputModeToggle(state)
        Box(modifier = Modifier.width(1.dp).height(22.dp).background(MzColors.Line))
        DockAction(
            icon = Icons.Outlined.Mouse,
            label = "左键",
            active = state.dragActive,
            onClick = { state.sendClickAtCursor(1) },
        )
        DockAction(
            icon = Icons.Outlined.Mouse,
            label = "右键",
            active = false,
            onClick = {
                state.sendClickAtCursor(3)
                state.showToast("已发送鼠标右键")
            },
        )
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(
                    if (state.watchOnly) MzColors.Accent2.copy(alpha = 0.18f)
                    else Color.White.copy(alpha = 0.035f),
                )
                .border(
                    1.dp,
                    if (state.watchOnly) MzColors.Accent2.copy(alpha = 0.45f) else MzColors.Line,
                    RoundedCornerShape(8.dp),
                )
                .clickable { state.toggleWatchOnly() }
                .padding(horizontal = 9.dp, vertical = 6.dp),
        ) {
            Text(
                if (state.watchOnly) "观看中" else "观看",
                style = MzType.mono(
                    size = 10,
                    color = if (state.watchOnly) Color(0xFFFFD0B5) else MzColors.Muted,
                    weight = if (state.watchOnly) FontWeight.Medium else FontWeight.Normal,
                ),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color.White.copy(alpha = 0.035f))
                .border(1.dp, MzColors.Line, RoundedCornerShape(8.dp))
                .clickable { state.openTerminal() }
                .padding(horizontal = 9.dp, vertical = 6.dp),
        ) {
            Text(
                "终端",
                style = MzType.mono(size = 10, color = MzColors.Muted),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color.White.copy(alpha = 0.035f))
                .border(1.dp, MzColors.Line, RoundedCornerShape(8.dp))
                .clickable { state.openFilePanel() }
                .padding(horizontal = 9.dp, vertical = 6.dp),
        ) {
            Text(
                "文件",
                style = MzType.mono(size = 10, color = MzColors.Muted),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color.White.copy(alpha = 0.035f))
                .border(1.dp, MzColors.Line, RoundedCornerShape(8.dp))
                .clickable { state.openMonitorPanel() }
                .padding(horizontal = 9.dp, vertical = 6.dp),
        ) {
            Text(
                "显示器",
                style = MzType.mono(size = 10, color = MzColors.Muted),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color.White.copy(alpha = 0.035f))
                .border(1.dp, MzColors.Line, RoundedCornerShape(8.dp))
                .clickable { state.openWindowPanel() }
                .padding(horizontal = 9.dp, vertical = 6.dp),
        ) {
            Text(
                "应用",
                style = MzType.mono(size = 10, color = MzColors.Muted),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(
                    if (state.audioMuted) MzColors.Accent2.copy(alpha = 0.16f)
                    else Color.White.copy(alpha = 0.035f),
                )
                .border(
                    1.dp,
                    if (state.audioMuted) MzColors.Accent2.copy(alpha = 0.4f) else MzColors.Line,
                    RoundedCornerShape(8.dp),
                )
                .clickable { state.toggleAudioMute() }
                .padding(horizontal = 9.dp, vertical = 6.dp),
        ) {
            Text(
                if (state.audioMuted) "静音" else "声音",
                style = MzType.mono(
                    size = 10,
                    color = if (state.audioMuted) Color(0xFFFFD0B5) else MzColors.Muted,
                ),
            )
        }
        Box(modifier = Modifier.width(1.dp).height(22.dp).background(MzColors.Line))
        modKeys.forEach { mod ->
            val active = state.mods.contains(mod)
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (active) MzColors.Accent.copy(alpha = 0.18f) else Color.White.copy(alpha = 0.035f))
                    .border(
                        1.dp,
                        if (active) MzColors.Accent.copy(alpha = 0.35f) else MzColors.Line,
                        RoundedCornerShape(8.dp),
                    )
                    .clickable { state.toggleMod(mod) }
                    .padding(horizontal = 9.dp, vertical = 6.dp),
            ) {
                Text(
                    mod,
                    style = MzType.mono(
                        size = 10,
                        color = if (active) Color(0xFFFFD0B5) else MzColors.Muted,
                        weight = if (active) FontWeight.Medium else FontWeight.Normal,
                    ),
                )
            }
        }
        Box(modifier = Modifier.width(1.dp).height(22.dp).background(MzColors.Line))
        DockAction(
            icon = Icons.Outlined.Keyboard,
            label = "键盘",
            active = state.keyboardVisible,
            onClick = { state.keyboardVisible = !state.keyboardVisible },
        )
        DockAction(
            icon = Icons.Outlined.PowerSettingsNew,
            label = "断开",
            active = false,
            danger = true,
            onClick = { state.disconnect() },
        )
    }
}

@Composable
private fun WindowOverlay(state: AppState) {
    BackHandler { state.closeWindowPanel() }
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xE6000000))
            .clickable { },
        contentAlignment = Alignment.Center,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .widthIn(max = 640.dp)
                .padding(18.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(Color(0xFF0A0F18))
                .border(1.dp, MzColors.Line, RoundedCornerShape(14.dp))
                .padding(16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "选择远程应用",
                    color = Color(0xFFB8F5E4),
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.weight(1f))
                MzTextButton("刷新", onClick = { state.refreshWindows() })
                MzTextButton("关闭", onClick = { state.closeWindowPanel() })
            }
            Spacer(Modifier.height(10.dp))
            WindowRow(
                title = "完整桌面",
                detail = "所有显示器 · 原桌面",
                selected = state.currentWindow < 0,
                onClick = { state.selectWindow(-1) },
            )
            Spacer(Modifier.height(8.dp))
            state.windows.forEach { window ->
                WindowRow(
                    title = window.title,
                    detail = "${window.width}×${window.height}",
                    selected = state.currentWindow == window.index,
                    onClick = { state.selectWindow(window.index) },
                )
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

@Composable
private fun WindowRow(
    title: String,
    detail: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(9.dp))
            .background(
                if (selected) MzColors.Accent2.copy(alpha = 0.12f)
                else Color.White.copy(alpha = 0.03f),
            )
            .border(
                1.dp,
                if (selected) MzColors.Accent2.copy(alpha = 0.45f) else MzColors.Line,
                RoundedCornerShape(9.dp),
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(title, color = MzColors.Text, fontSize = 12.sp)
            Spacer(Modifier.height(2.dp))
            Text(detail, style = MzType.mono(size = 10, color = MzColors.Muted))
        }
        if (selected) {
            Text("当前", color = MzColors.Accent2, fontSize = 10.sp)
        }
    }
}

@Composable
private fun MonitorOverlay(state: AppState) {
    BackHandler { state.closeMonitorPanel() }
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xE6000000))
            .clickable { },
        contentAlignment = Alignment.Center,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .widthIn(max = 640.dp)
                .padding(18.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(Color(0xFF0A0F18))
                .border(1.dp, MzColors.Line, RoundedCornerShape(14.dp))
                .padding(16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "选择被控显示器",
                    color = Color(0xFFB8F5E4),
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.weight(1f))
                MzTextButton("关闭", onClick = { state.closeMonitorPanel() })
            }
            Spacer(Modifier.height(10.dp))
            state.monitors.forEach { monitor ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(9.dp))
                        .background(
                            if (monitor.index == state.currentMonitor) {
                                MzColors.Accent2.copy(alpha = 0.12f)
                            } else {
                                Color.White.copy(alpha = 0.03f)
                            },
                        )
                        .border(
                            1.dp,
                            if (monitor.index == state.currentMonitor) {
                                MzColors.Accent2.copy(alpha = 0.45f)
                            } else {
                                MzColors.Line
                            },
                            RoundedCornerShape(9.dp),
                        )
                        .clickable { state.selectMonitor(monitor.index) }
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            if (monitor.primary) "主显示器 · ${monitor.name}" else monitor.name,
                            color = MzColors.Text,
                            fontSize = 12.sp,
                        )
                        Spacer(Modifier.height(2.dp))
                        Text(
                            "${monitor.width}×${monitor.height}",
                            style = MzType.mono(size = 10, color = MzColors.Muted),
                        )
                    }
                    if (monitor.index == state.currentMonitor) {
                        Text("当前", color = MzColors.Accent2, fontSize = 10.sp)
                    }
                }
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

@Composable
private fun FileTransferOverlay(state: AppState) {
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
            if (uris.isNotEmpty()) state.sendPickedFiles(uris)
        }
    val folderLauncher =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
            if (uri != null) state.sendPickedFolder(uri)
        }
    BackHandler {
        if (state.fileSending) state.cancelFileSend() else state.closeFilePanel()
    }
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xF0000000))
            .clickable { },
        contentAlignment = Alignment.Center,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .widthIn(max = 720.dp)
                .padding(18.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(Color(0xFF0A0F18))
                .border(1.dp, MzColors.Line, RoundedCornerShape(14.dp))
                .padding(18.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "发送文件到电脑",
                    color = Color(0xFFB8F5E4),
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.weight(1f))
                if (!state.fileSending) {
                    MzTextButton("关闭", onClick = { state.closeFilePanel() })
                }
            }
            Spacer(Modifier.height(12.dp))
            if (state.fileName.isEmpty()) {
                Text(
                    "选择手机中的一个/多个文件或文件夹发送到被控端。接收端需要以 --file-dir 启动并启用文件接收。",
                    color = MzColors.Muted,
                    fontSize = 11.sp,
                )
            } else {
                Text(
                    state.fileName,
                    color = Color(0xFFD9E2F0),
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    "${formatBytes(state.fileSent)} / ${formatBytes(state.fileSize)}",
                    style = MzType.mono(size = 10, color = MzColors.Muted),
                )
                if (state.fileSending && state.fileSpeedBps > 0) {
                    Spacer(Modifier.height(2.dp))
                    Text(
                        formatBytes(state.fileSpeedBps) + "/s" +
                            if (state.fileEtaSeconds >= 0) {
                                " · 剩余 ${state.fileEtaSeconds}s"
                            } else {
                                ""
                            },
                        style = MzType.mono(size = 9, color = MzColors.Dim),
                    )
                }
                Spacer(Modifier.height(8.dp))
                val progress = if (state.fileSize > 0) {
                    (state.fileSent.toDouble() / state.fileSize).toFloat().coerceIn(0f, 1f)
                } else {
                    0f
                }
                LinearProgressIndicator(
                    progress = { progress },
                    modifier = Modifier.fillMaxWidth(),
                    color = MzColors.Accent2,
                    trackColor = Color(0xFF1A2432),
                )
            }
            if (state.fileStatus.isNotEmpty()) {
                Spacer(Modifier.height(10.dp))
                Text(
                    state.fileStatus,
                    color = if (state.fileError != null) Color(0xFFFFB4A8) else MzColors.Muted,
                    fontSize = 11.sp,
                )
            }
            if (state.fileQueueCount > 0) {
                Spacer(Modifier.height(4.dp))
                Text(
                    "队列中还有 ${state.fileQueueCount} 个文件",
                    color = MzColors.Dim,
                    fontSize = 10.sp,
                )
            }
            Spacer(Modifier.height(16.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (!state.fileSending && !state.fileScanning) {
                    MzTextButton("选择文件", onClick = { launcher.launch(arrayOf("*/*")) })
                    Spacer(Modifier.width(10.dp))
                    MzTextButton("选择文件夹", onClick = { folderLauncher.launch(null) })
                } else {
                    if (state.fileSending) {
                        MzTextButton("取消发送", onClick = { state.cancelFileSend() })
                    } else {
                        Text("正在扫描文件夹…", color = MzColors.Muted, fontSize = 10.sp)
                    }
                }
                Spacer(Modifier.weight(1f))
                Text(
                    "64KB 分块 · SHA-256 校验",
                    color = MzColors.Muted,
                    fontSize = 9.sp,
                )
            }
        }
    }
}

private fun formatBytes(bytes: Long): String {
    if (bytes < 1024) return "$bytes B"
    val units = arrayOf("KB", "MB", "GB")
    var value = bytes.toDouble()
    var unit = -1
    while (value >= 1024 && unit < units.lastIndex) {
        value /= 1024
        unit += 1
    }
    return String.format(Locale.US, "%.1f %s", value, units[unit])
}

@Composable
private fun TerminalOverlay(state: AppState) {
    BackHandler { state.closeTerminal() }
    val clipboard = LocalClipboardManager.current
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xF0000000))
            .clickable { },
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .imePadding()
                .padding(horizontal = 18.dp, vertical = 12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                val backendLabel = when (state.terminalBackend) {
                    "conpty" -> "ConPTY"
                    "pipe" -> "管道回退"
                    else -> null
                }
                Text(
                    "远程终端",
                    color = Color(0xFFB8F5E4),
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    buildString {
                        append("PowerShell")
                        if (backendLabel != null) append(" · $backendLabel")
                        if (state.terminalRunning) append(" · 运行中")
                    },
                    color = MzColors.Muted,
                    fontSize = 10.sp,
                )
                Spacer(Modifier.weight(1f))
                MzTextButton(
                    "复制",
                    onClick = {
                        if (state.terminalOutput.isNotEmpty()) {
                            clipboard.setText(AnnotatedString(state.terminalOutput))
                        }
                    },
                )
                Spacer(Modifier.width(8.dp))
                MzTextButton("清屏", onClick = { state.clearTerminalOutput() })
                Spacer(Modifier.width(8.dp))
                MzTextButton("关闭", onClick = { state.closeTerminal() })
            }
            Spacer(Modifier.height(8.dp))
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(Color(0xFF05080D))
                    .border(1.dp, MzColors.Line, RoundedCornerShape(10.dp)),
            ) {
                val scroll = rememberScrollState()
                Text(
                    state.terminalOutput.ifEmpty { "远程终端已就绪，输入命令后点「发送」或按键盘发送键。\n" },
                    style = MzType.mono(size = 11, color = Color(0xFFCBE8D7)),
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(10.dp)
                        .verticalScroll(scroll),
                )
                LaunchedEffect(state.terminalOutput) {
                    scroll.scrollTo(scroll.maxValue)
                }
            }
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    value = state.terminalInput,
                    onValueChange = { state.terminalInput = it },
                    modifier = Modifier.weight(1f),
                    singleLine = true,
                    placeholder = { Text("输入 PowerShell 命令…", color = MzColors.Muted, fontSize = 11.sp) },
                    textStyle = MzType.mono(size = 12, color = Color(0xFFD9E2F0)),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { state.sendTerminalLine() }),
                )
                Spacer(Modifier.width(8.dp))
                MzTextButton(
                    "粘贴",
                    onClick = {
                        val text = clipboard.getText()?.text
                        if (!text.isNullOrEmpty()) {
                            state.terminalInput = text.replace("\r", "").replace("\n", " ")
                        }
                    },
                )
                MzTextButton("↑", onClick = { state.recallTerminalHistory(-1) })
                MzTextButton("↓", onClick = { state.recallTerminalHistory(1) })
                Spacer(Modifier.width(4.dp))
                MzTextButton("发送", onClick = { state.sendTerminalLine() })
            }
        }
    }
}

@Composable
private fun InputModeToggle(state: AppState) {
    Row(
        modifier = Modifier
            .height(32.dp)
            .clip(RoundedCornerShape(9.dp))
            .border(1.dp, MzColors.Line, RoundedCornerShape(9.dp))
            .background(Color.White.copy(alpha = 0.04f)),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        InputModeOption("鼠标", state.inputMode == InputMode.Mouse) {
            state.selectInputMode(InputMode.Mouse)
        }
        InputModeOption("触屏", state.inputMode == InputMode.Touch) {
            state.selectInputMode(InputMode.Touch)
        }
    }
}

@Composable
private fun InputModeOption(label: String, selected: Boolean, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .fillMaxHeight()
            .background(if (selected) MzColors.Accent.copy(alpha = 0.22f) else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = if (selected) Color(0xFFFFD0B5) else MzColors.Muted,
            fontSize = 10.sp,
            fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
            maxLines = 1,
        )
    }
}

@Composable
private fun DockAction(
    icon: ImageVector,
    label: String,
    active: Boolean,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val contentColor = when {
        danger -> Color(0xFFFFB3BA)
        active -> Color(0xFFFFD0B5)
        else -> Color(0xFFD9E2F0)
    }
    val bg = when {
        danger -> MzColors.Red.copy(alpha = 0.1f)
        active -> MzColors.Accent.copy(alpha = 0.16f)
        else -> Color.White.copy(alpha = 0.04f)
    }
    val border = when {
        danger -> MzColors.Red.copy(alpha = 0.3f)
        active -> MzColors.Accent.copy(alpha = 0.3f)
        else -> MzColors.Line
    }
    Row(
        modifier = Modifier
            .height(32.dp)
            .clip(RoundedCornerShape(9.dp))
            .background(bg)
            .border(1.dp, border, RoundedCornerShape(9.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, tint = contentColor, modifier = Modifier.size(14.dp))
        Spacer(Modifier.width(5.dp))
        Text(label, color = contentColor, fontSize = 10.5.sp, maxLines = 1)
    }
}

private data class VKey(
    val label: String,
    val value: String,
    val weight: Float = 1f,
    val fn: Boolean = false,
)

@Composable
private fun VirtualKeyboard(state: AppState, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp)
    var symbolLayer by remember { mutableStateOf(false) }
    var fnRow by remember { mutableStateOf(false) }
    val rows = if (symbolLayer) {
        listOf(
            "1234567890".map { VKey(it.toString(), it.toString()) },
            "!@#$%^&*()".map { VKey(it.toString(), it.toString()) },
            listOf("-", "_", "=", "+", "/", "\\", ":", ";", "'", "\"").map { VKey(it, it) },
            listOf(
                VKey("ABC", "ABC", weight = 2.0f, fn = true),
                VKey("，", ",", fn = true),
                VKey("空格", "空格", weight = 4.5f, fn = true),
                VKey("。", ".", fn = true),
                VKey("⌫", "Backspace", weight = 1.8f, fn = true),
                VKey("↵", "Enter", weight = 1.8f, fn = true),
            ),
        )
    } else {
        listOf(
            if (fnRow) {
                (1..12).map { VKey("F$it", "F$it", fn = true) }
            } else {
                "qwertyuiop".map { VKey(it.toString(), it.toString()) }
            },
            "asdfghjkl".map { VKey(it.toString(), it.toString()) },
            listOf(
                VKey("⇧", "Shift", weight = 2.2f, fn = true),
            ) + "zxcvbnm".map { VKey(it.toString(), it.toString()) } + listOf(
                VKey("⌫", "Backspace", weight = 2.2f, fn = true),
            ),
            listOf(
                VKey("123", "123", weight = 2.0f, fn = true),
                VKey("Fn", "Fn", weight = 1.3f, fn = true),
                VKey("，", ",", fn = true),
                VKey("空格", "空格", weight = 4.5f, fn = true),
                VKey("。", ".", fn = true),
                VKey("↵", "Enter", weight = 2.2f, fn = true),
            ),
        )
    }

    Column(
        modifier = modifier
            .clip(shape)
            .background(Color(0xFF101724))
            .border(1.dp, MzColors.Line2, shape)
            .navigationBarsPadding()
            .padding(start = 6.dp, end = 6.dp, top = 8.dp, bottom = 12.dp),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 10.dp)
                .padding(bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("虚拟键盘", color = MzColors.Text, fontSize = 11.sp, fontWeight = FontWeight.Medium)
            Spacer(Modifier.weight(1f))
            val comboLabel = buildList {
                if (state.shiftOn) add("Shift")
                addAll(state.mods)
            }.joinToString(" + ")
            Text(
                if (comboLabel.isNotEmpty()) "$comboLabel + 按键发送" else "按键发送",
                color = MzColors.Muted,
                fontSize = 10.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            Spacer(Modifier.width(8.dp))
            MzTextButton(
                text = "完成",
                fontSize = 10,
                color = MzColors.Muted,
                onClick = { state.keyboardVisible = false },
            )
        }
        rows.forEachIndexed { index, keys ->
            if (index > 0) Spacer(Modifier.height(4.dp))
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = if (index == 1) 12.dp else 0.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                keys.forEach { key ->
                    val activeKey = (key.value == "Shift" && state.shiftOn) ||
                        (key.value == "Fn" && fnRow)
                    Box(
                        modifier = Modifier
                            .weight(key.weight)
                            .height(31.dp)
                            .clip(RoundedCornerShape(7.dp))
                            .background(
                                when {
                                    activeKey -> MzColors.Accent.copy(alpha = 0.22f)
                                    key.fn -> Color.White.copy(alpha = 0.055f)
                                    else -> Color.White.copy(alpha = 0.09f)
                                },
                            )
                            .clickable {
                                when (key.value) {
                                    "123" -> symbolLayer = true
                                    "ABC" -> symbolLayer = false
                                    "Fn" -> fnRow = !fnRow
                                    else -> state.sendKey(key.value)
                                }
                            },
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = key.label,
                            style = if (key.fn) {
                                androidx.compose.ui.text.TextStyle(
                                    color = if (activeKey) Color(0xFFFFD0B5) else MzColors.Muted,
                                    fontSize = (if (key.label == "空格") 11 else 10).sp,
                                )
                            } else {
                                MzType.mono(size = 12, color = Color.White)
                            },
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}
