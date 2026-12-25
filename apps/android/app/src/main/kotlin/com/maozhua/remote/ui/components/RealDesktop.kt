package com.maozhua.remote.ui.components

import androidx.compose.foundation.Image
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.maozhua.remote.state.AppState
import com.maozhua.remote.ui.theme.MzColors
import com.maozhua.remote.ui.theme.MzType
import kotlin.math.roundToInt

/**
 * 真实远端画面：显示 WebRTC DataChannel 收到的 Windows JPEG 帧（H.264 视频轨激活前/回退时）。
 *
 * `overlayOnly = true` 时不绘制背景与 JPEG 帧，仅保留坐标读数与状态点，
 * 让底层 SurfaceViewRenderer 的 H.264 视频画面透出。Windows 光标由被控端
 * 以真实光标形状合成进捕获画面，不再在客户端画圆点。
 */
@Composable
fun RealDesktopView(
    state: AppState,
    modifier: Modifier = Modifier,
    overlayOnly: Boolean = false,
) {
    var viewSize by remember { mutableStateOf(IntSize.Zero) }
    Box(
        modifier = modifier
            .clipToBounds()
            .onSizeChanged { viewSize = it }
            .then(if (overlayOnly) Modifier else Modifier.background(Color.Black)),
    ) {
        val frame = state.remoteFrame
        val drawImage = !overlayOnly && frame != null
        val cursorImage = remember(state.cursorBitmap) { state.cursorBitmap?.asImageBitmap() }
        if (drawImage || overlayOnly) {
            // 缩放/平移只作用于画面；坐标读数、状态点、HUD 保持固定。
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .graphicsLayer {
                        scaleX = state.zoom
                        scaleY = state.zoom
                        translationX = state.panX * viewSize.width
                        translationY = state.panY * viewSize.height
                        transformOrigin = TransformOrigin.Center
                    },
            ) {
                if (!overlayOnly) {
                    frame?.let { image ->
                        Image(
                            bitmap = image.asImageBitmap(),
                            contentDescription = "Windows 远端画面",
                            modifier = Modifier.fillMaxSize(),
                            contentScale = ContentScale.Fit,
                        )
                    }
                }
                Canvas(modifier = Modifier.fillMaxSize()) {
                    if (!state.cursorVisible) return@Canvas
                    val x = state.cursorX * size.width
                    val y = state.cursorY * size.height
                    if (cursorImage != null) {
                        val remoteWidth = state.remoteWidth.coerceAtLeast(1)
                        val targetHeight = (cursorImage.height * size.width / remoteWidth)
                            .coerceIn(18.dp.toPx(), 44.dp.toPx())
                        val scale = targetHeight / cursorImage.height
                        val dstWidth = (cursorImage.width * scale).roundToInt().coerceAtLeast(1)
                        val dstHeight = (cursorImage.height * scale).roundToInt().coerceAtLeast(1)
                        drawImage(
                            image = cursorImage,
                            dstOffset = IntOffset(
                                (x - state.cursorHotX * scale).roundToInt(),
                                (y - state.cursorHotY * scale).roundToInt(),
                            ),
                            dstSize = IntSize(dstWidth, dstHeight),
                            filterQuality = FilterQuality.Low,
                        )
                    } else {
                        // 形状还没到（或读取失败）：先画一个默认箭头，保证触摸板有即时反馈。
                        val s = 1.15.dp.toPx()
                        val arrow = Path().apply {
                            moveTo(x, y)
                            lineTo(x, y + 17f * s)
                            lineTo(x + 4.2f * s, y + 13f * s)
                            lineTo(x + 7f * s, y + 19.5f * s)
                            lineTo(x + 9.6f * s, y + 18.4f * s)
                            lineTo(x + 6.9f * s, y + 12.2f * s)
                            lineTo(x + 12.4f * s, y + 12.2f * s)
                            close()
                        }
                        drawPath(arrow, Color.White)
                        drawPath(arrow, Color(0xCC000000), style = Stroke(width = 1.2f * s))
                    }
                }
            }
        } else {
            Column(
                modifier = Modifier.align(Alignment.Center),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                CircularProgressIndicator(
                    color = MzColors.Accent,
                    strokeWidth = 2.dp,
                    modifier = Modifier.size(26.dp),
                )
                Spacer(Modifier.height(10.dp))
                Text("等待 Windows 画面...", color = MzColors.Muted, fontSize = 11.sp)
            }
        }

        // 右下角坐标读数
        Box(
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .padding(8.dp)
                .clip(RoundedCornerShape(7.dp))
                .background(Color(0xFF060A11).copy(alpha = 0.78f))
                .padding(horizontal = 7.dp, vertical = 4.dp),
        ) {
            Text(
                "x ${(state.cursorX * state.remoteWidth).roundToInt()} · y ${(state.cursorY * state.remoteHeight).roundToInt()}",
                style = MzType.mono(size = 9, color = MzColors.Muted),
            )
        }

        // 右上角在线状态点
        Box(
            modifier = Modifier
                .align(Alignment.TopEnd)
                .padding(10.dp)
                .size(8.dp)
                .clip(CircleShape)
                .background(MzColors.Mint),
        )
    }
}
