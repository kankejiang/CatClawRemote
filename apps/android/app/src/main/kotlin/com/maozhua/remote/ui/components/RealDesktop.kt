package com.maozhua.remote.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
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
 * `overlayOnly = true` 时不绘制背景与 JPEG 帧，仅保留模拟光标、坐标读数与状态点，
 * 让底层 SurfaceViewRenderer 的 H.264 视频画面透出。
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
        if (drawImage || overlayOnly) {
            // 缩放/平移只作用于画面与模拟光标；坐标读数、状态点、HUD 保持固定。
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
                if (drawImage && frame != null) {
                    Image(
                        bitmap = frame.asImageBitmap(),
                        contentDescription = "Windows 远端画面",
                        modifier = Modifier.fillMaxSize(),
                        contentScale = ContentScale.Fit,
                    )
                }
                // 模拟鼠标光标：贴在触点/拖动位置；长按拖拽时高亮外圈
                Canvas(modifier = Modifier.matchParentSize()) {
                    val center = Offset(size.width * state.cursorX, size.height * state.cursorY)
                    if (state.dragActive) {
                        drawCircle(
                            color = MzColors.Accent.copy(alpha = 0.28f),
                            radius = 17.dp.toPx(),
                            center = center,
                        )
                    }
                    drawCircle(
                        color = if (state.dragActive) MzColors.Accent else Color.White.copy(alpha = 0.92f),
                        radius = 5.dp.toPx(),
                        center = center,
                    )
                    drawCircle(
                        color = MzColors.Accent,
                        radius = if (state.dragActive) 13.dp.toPx() else 10.dp.toPx(),
                        center = center,
                        style = Stroke(width = 1.6.dp.toPx()),
                    )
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
