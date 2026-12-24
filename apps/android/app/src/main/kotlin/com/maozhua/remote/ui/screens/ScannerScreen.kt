package com.maozhua.remote.ui.screens

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.AppState
import com.maozhua.remote.state.MzScreen
import com.maozhua.remote.ui.components.CircleIconButton
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.components.MzTextButton
import com.maozhua.remote.ui.theme.MzColors

@Composable
fun ScannerScreen(state: AppState) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xFF05080E)),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .navigationBarsPadding()
                .padding(horizontal = 18.dp)
                .padding(top = 12.dp, bottom = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                CircleIconButton(
                    Icons.AutoMirrored.Outlined.KeyboardArrowLeft,
                    onClick = { state.navigate(MzScreen.Home) },
                    iconSize = 16.dp,
                )
                Spacer(Modifier.weight(1f))
                Text("扫码连接", color = MzColors.Muted, fontSize = 12.sp)
                Spacer(Modifier.weight(1f))
                Spacer(Modifier.size(34.dp))
            }
            Spacer(Modifier.height(22.dp))
            Column(modifier = Modifier.fillMaxWidth()) {
                Text(
                    "扫描电脑上的二维码",
                    color = MzColors.Text,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Spacer(Modifier.height(6.dp))
                Text(
                    "打开电脑端「本机被控」，用手机对准二维码即可自动填入设备码。",
                    color = MzColors.Muted,
                    fontSize = 11.5.sp,
                    lineHeight = 17.sp,
                )
            }
            Spacer(Modifier.height(24.dp))
            Viewfinder()
            Spacer(Modifier.height(26.dp))
            MzButton(
                text = "模拟扫描成功",
                icon = Icons.Outlined.Check,
                primary = true,
                onClick = {
                    state.code = "MZ-8F3K-2Q"
                    state.navigate(MzScreen.Home)
                    state.showToast("已识别设备码：MZ-8F3K-2Q")
                },
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(12.dp))
            MzTextButton(
                text = "手动输入设备码",
                fontSize = 11,
                onClick = { state.navigate(MzScreen.Home) },
            )
        }
    }
}

@Composable
private fun Viewfinder() {
    val transition = rememberInfiniteTransition(label = "scan")
    val scanProgress by transition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 2200, easing = LinearEasing),
            repeatMode = RepeatMode.Reverse,
        ),
        label = "scanLine",
    )

    BoxWithConstraints(
        modifier = Modifier
            .size(236.dp)
            .clip(RoundedCornerShape(24.dp))
            .background(Color.White.copy(alpha = 0.035f))
            .border(1.dp, Color.White.copy(alpha = 0.1f), RoundedCornerShape(24.dp)),
    ) {
        // 四角取景框
        Canvas(modifier = Modifier.matchParentSize()) {
            val inset = 10.dp.toPx()
            val arm = 30.dp.toPx()
            val stroke = 2.dp.toPx()
            val color = MzColors.Accent
            fun corner(x: Float, y: Float, dx: Float, dy: Float) {
                drawLine(color, Offset(x, y), Offset(x + arm * dx, y), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(color, Offset(x, y), Offset(x, y + arm * dy), strokeWidth = stroke, cap = StrokeCap.Round)
            }
            corner(inset, inset, 1f, 1f)
            corner(size.width - inset, inset, -1f, 1f)
            corner(inset, size.height - inset, 1f, -1f)
            corner(size.width - inset, size.height - inset, -1f, -1f)
        }

        // 二维码示意
        Canvas(
            modifier = Modifier
                .align(Alignment.Center)
                .size(110.dp),
        ) {
            val n = 21
            val m = size.minDimension / n
            val white = Color.White.copy(alpha = 0.85f)
            val dark = Color(0xFF0B0F16)

            fun finder(ox: Int, oy: Int) {
                drawRect(white, Offset(ox * m, oy * m), Size(7 * m, 7 * m))
                drawRect(dark, Offset((ox + 1) * m, (oy + 1) * m), Size(5 * m, 5 * m))
                drawRect(white, Offset((ox + 2) * m, (oy + 2) * m), Size(3 * m, 3 * m))
            }

            finder(0, 0)
            finder(14, 0)
            finder(0, 14)

            for (r in 0 until n) {
                for (c in 0 until n) {
                    val inFinder =
                        (r < 8 && c < 8) || (r < 8 && c >= 13) || (r >= 13 && c < 8)
                    if (inFinder) continue
                    val on = (r * 7 + c * 13 + r * c * 3) % 7 < 3
                    if (on) {
                        drawRect(
                            white,
                            Offset(c * m + m * 0.1f, r * m + m * 0.1f),
                            Size(m * 0.8f, m * 0.8f),
                        )
                    }
                }
            }
        }

        // 扫描线
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp)
                .height(2.dp)
                .offset(y = 16.dp + (maxHeight - 36.dp) * scanProgress)
                .background(
                    Brush.horizontalGradient(
                        listOf(Color.Transparent, Color(0xFFFF9A5A), Color.Transparent),
                    ),
                ),
        )
    }
}
