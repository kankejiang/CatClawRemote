package com.maozhua.remote.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.AppState
import com.maozhua.remote.ui.components.RadarPulse
import com.maozhua.remote.ui.theme.MzColors

private val connectSteps = listOf(
    "解析设备码并连接局域网网关",
    "ICE 打洞 · P2P 直连",
    "DTLS 握手与身份校验",
    "请求桌面视频与输入通道",
)

/** 连接中全屏遮罩：雷达动画 + 四步连接进度。 */
@Composable
fun ConnectingOverlay(state: AppState) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xFF060A11).copy(alpha = 0.94f)),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.padding(24.dp),
        ) {
            RadarPulse(size = 110.dp, coreSize = 54.dp)
            Spacer(Modifier.height(16.dp))
            Text(
                "正在连接 ${state.deviceName}",
                color = MzColors.Text,
                fontSize = 17.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.height(5.dp))
            Text(
                "${state.code} · 优先 P2P 直连，失败自动回退 TURN",
                color = MzColors.Muted,
                fontSize = 11.5.sp,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(20.dp))
            Column(modifier = Modifier.width(230.dp)) {
                connectSteps.forEachIndexed { index, text ->
                    if (index > 0) Spacer(Modifier.height(7.dp))
                    StepRow(index = index, text = text, step = state.connectingStep)
                }
            }
        }
    }
}

@Composable
private fun StepRow(index: Int, text: String, step: Int) {
    val done = index < step
    val active = index == step
    val textColor = when {
        done -> Color(0xFF9BEED6)
        active -> Color.White
        else -> MzColors.Dim
    }
    Row(
        modifier = Modifier
            .width(230.dp)
            .clip(RoundedCornerShape(11.dp))
            .background(if (active) MzColors.Accent.copy(alpha = 0.1f) else Color.Transparent)
            .border(
                1.dp,
                if (active) MzColors.Accent.copy(alpha = 0.24f) else Color.Transparent,
                RoundedCornerShape(11.dp),
            )
            .padding(horizontal = 10.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(19.dp)
                .clip(CircleShape)
                .background(
                    when {
                        done -> MzColors.Mint.copy(alpha = 0.16f)
                        active -> MzColors.Accent.copy(alpha = 0.25f)
                        else -> Color.White.copy(alpha = 0.06f)
                    },
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (done) {
                Icon(
                    Icons.Outlined.Check,
                    contentDescription = null,
                    tint = MzColors.Mint,
                    modifier = Modifier.size(11.dp),
                )
            } else {
                Text(
                    "${index + 1}",
                    color = if (active) Color(0xFFFFD0B5) else MzColors.Muted,
                    fontSize = 9.sp,
                )
            }
        }
        Spacer(Modifier.width(10.dp))
        Text(text, color = textColor, fontSize = 11.sp)
    }
}
