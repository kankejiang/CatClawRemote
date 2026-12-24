package com.maozhua.remote.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Monitor
import androidx.compose.material.icons.outlined.Public
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.ui.theme.MzColors
import com.maozhua.remote.ui.theme.MzType
import kotlin.math.roundToInt

/** 远端光标箭头。 */
@Composable
fun CursorIcon(modifier: Modifier = Modifier) {
    Canvas(modifier = modifier.size(width = 12.dp, height = 15.dp)) {
        val s = size.width / 16f
        scale(scale = s, pivot = Offset.Zero) {
            val path = Path().apply {
                moveTo(1f, 1f)
                lineTo(13f, 8.2f)
                lineTo(6.9f, 9.3f)
                lineTo(4.6f, 15.4f)
                close()
            }
            drawPath(path, Color(0x99000000))
            drawPath(path, Color.White)
            drawPath(
                path,
                Color(0xFF1C2534),
                style = Stroke(width = 1.3f),
            )
        }
    }
}

/** Android 会话页中的被控桌面缩略画面（16:9 比例区域）。 */
@Composable
fun RemoteDesktopPreview(
    cursorX: Float,
    cursorY: Float,
    modifier: Modifier = Modifier,
) {
    BoxWithConstraints(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .border(1.dp, Color.White.copy(alpha = 0.12f), RoundedCornerShape(14.dp))
            .background(
                Brush.linearGradient(
                    colors = listOf(
                        Color(0xFF0A1A38),
                        Color(0xFF0C2F4A),
                        Color(0xFF12384A),
                        Color(0xFF2A2338),
                    ),
                ),
            ),
    ) {
        // 壁纸光斑
        Canvas(modifier = Modifier.matchParentSize()) {
            fun glow(center: Offset, radius: Float, color: Color) {
                drawCircle(
                    brush = Brush.radialGradient(
                        colors = listOf(color, color.copy(alpha = 0f)),
                        center = center,
                        radius = radius,
                    ),
                    radius = radius,
                    center = center,
                )
            }
            glow(Offset(size.width * 0.25f, size.height * 0.35f), size.width * 0.45f, MzColors.Accent.copy(alpha = 0.26f))
            glow(Offset(size.width * 0.80f, size.height * 0.70f), size.width * 0.42f, Color(0xFF3CBEC8).copy(alpha = 0.26f))
        }

        // 桌面图标
        Column(
            modifier = Modifier
                .align(Alignment.TopStart)
                .padding(start = 8.dp, top = 8.dp),
            verticalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            MiniDesktopIcon(Icons.Outlined.Monitor, "此电脑")
            MiniDesktopIcon(Icons.Outlined.Folder, "项目")
        }

        // 迷你窗口
        Box(
            modifier = Modifier
                .offset(x = maxWidth * 0.26f, y = maxHeight * 0.14f)
                .size(width = maxWidth * 0.50f, height = maxHeight * 0.52f)
                .clip(RoundedCornerShape(7.dp))
                .background(Color(0xFF0E131D).copy(alpha = 0.92f))
                .border(1.dp, Color.White.copy(alpha = 0.15f), RoundedCornerShape(7.dp)),
        ) {
            Column {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(15.dp)
                        .background(Color.White.copy(alpha = 0.07f))
                        .padding(horizontal = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    repeat(3) {
                        Box(
                            modifier = Modifier
                                .padding(end = 3.dp)
                                .size(4.dp)
                                .clip(CircleShape)
                                .background(Color.White.copy(alpha = 0.3f)),
                        )
                    }
                    Spacer(Modifier.width(2.dp))
                    Text("项目文档.md", color = Color(0xFFCBD6E6), fontSize = 6.sp, maxLines = 1)
                }
                Column(modifier = Modifier.padding(horizontal = 8.dp, vertical = 7.dp)) {
                    Text(
                        "远程会话演示",
                        color = Color.White,
                        fontSize = 7.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Spacer(Modifier.height(4.dp))
                    MiniLine(1f)
                    MiniLine(1f)
                    MiniLine(0.58f)
                    MiniLine(0.74f)
                }
            }
        }

        // 任务栏
        Row(
            modifier = Modifier
                .align(Alignment.BottomStart)
                .fillMaxWidth()
                .height(22.dp)
                .background(Color(0xFF080C14).copy(alpha = 0.72f))
                .padding(horizontal = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Center,
        ) {
            PawLogo(size = 15.dp, radius = 4.dp, withShadow = false)
            Spacer(Modifier.width(4.dp))
            MiniTask(AppIcon.Folder)
            Spacer(Modifier.width(4.dp))
            MiniTask(AppIcon.Public)
            Spacer(Modifier.width(6.dp))
            Text("10:24", color = Color(0xFFC8D4E6), fontSize = 7.sp)
        }

        // 统计角标
        Box(
            modifier = Modifier
                .align(Alignment.TopEnd)
                .padding(7.dp)
                .clip(RoundedCornerShape(6.dp))
                .background(Color(0xFF05090F).copy(alpha = 0.6f))
                .border(1.dp, Color.White.copy(alpha = 0.13f), RoundedCornerShape(6.dp))
                .padding(horizontal = 6.dp, vertical = 3.dp),
        ) {
            Text("12 ms · 60 fps", color = Color(0xFFCFE7E1), fontSize = 8.sp)
        }

        // 坐标读数
        Box(
            modifier = Modifier
                .align(Alignment.BottomStart)
                .padding(start = 7.dp, bottom = 26.dp)
                .clip(RoundedCornerShape(6.dp))
                .background(Color(0xFF05090F).copy(alpha = 0.55f))
                .border(1.dp, Color.White.copy(alpha = 0.12f), RoundedCornerShape(6.dp))
                .padding(horizontal = 6.dp, vertical = 3.dp),
        ) {
            Text(
                "x ${(cursorX * 1920).roundToInt()} · y ${(cursorY * 1080).roundToInt()}",
                style = MzType.mono(size = 8, color = Color(0xFFD7E2F2)),
            )
        }

        // 远端光标
        CursorIcon(
            modifier = Modifier.offset(
                x = maxWidth * cursorX - 6.dp,
                y = maxHeight * cursorY - 7.dp,
            ),
        )
    }
}

@Composable
private fun MiniDesktopIcon(icon: ImageVector, label: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            modifier = Modifier
                .size(20.dp)
                .clip(RoundedCornerShape(5.dp))
                .background(Color.White.copy(alpha = 0.14f))
                .border(1.dp, Color.White.copy(alpha = 0.18f), RoundedCornerShape(5.dp)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(10.dp))
        }
        Spacer(Modifier.height(2.dp))
        Text(label, color = Color(0xFFEEF4FF), fontSize = 6.sp, maxLines = 1)
    }
}

@Composable
private fun MiniLine(widthFraction: Float) {
    Box(
        modifier = Modifier
            .padding(vertical = 2.dp)
            .fillMaxWidth(widthFraction)
            .height(3.dp)
            .clip(RoundedCornerShape(2.dp))
            .background(Color.White.copy(alpha = 0.12f)),
    )
}

private enum class AppIcon { Folder, Public }

@Composable
private fun MiniTask(icon: AppIcon) {
    Box(
        modifier = Modifier
            .size(15.dp)
            .clip(RoundedCornerShape(4.dp))
            .background(Color.White.copy(alpha = 0.06f)),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = when (icon) {
                AppIcon.Folder -> Icons.Outlined.Folder
                AppIcon.Public -> Icons.Outlined.Public
            },
            contentDescription = null,
            tint = Color(0xFFE8F0FF),
            modifier = Modifier.size(9.dp),
        )
    }
}
