package com.maozhua.remote.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Bolt
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Monitor
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Public
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.AppState
import com.maozhua.remote.state.DeviceItem
import com.maozhua.remote.state.MzScreen
import com.maozhua.remote.ui.components.CircleIconButton
import com.maozhua.remote.ui.components.IconBadge
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.components.MzInput
import com.maozhua.remote.ui.components.MzSectionTitle
import com.maozhua.remote.ui.components.MzTextButton
import com.maozhua.remote.ui.components.PawLogo
import com.maozhua.remote.ui.components.StatusPill
import com.maozhua.remote.ui.theme.MzColors

@Composable
fun HomeScreen(state: AppState) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp)
            .padding(top = 8.dp, bottom = 20.dp),
    ) {
        // 品牌头部
        Row(verticalAlignment = Alignment.CenterVertically) {
            PawLogo(size = 34.dp, radius = 11.dp)
            Spacer(Modifier.width(10.dp))
            Column {
                Text(
                    "猫爪远程",
                    color = MzColors.Text,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Spacer(Modifier.height(1.dp))
                Text("Android · Kotlin + Compose", color = MzColors.Dim, fontSize = 10.sp)
            }
            Spacer(Modifier.weight(1f))
            CircleIconButton(Icons.Outlined.Notifications, onClick = { state.showToast("暂无新通知") })
        }
        Spacer(Modifier.height(18.dp))

        HeroCard(state)
        Spacer(Modifier.height(12.dp))
        AntiFraudBanner()
        Spacer(Modifier.height(16.dp))

        // 最近使用
        MzSectionTitle("最近使用", "${state.recentDevices.size} 台设备")
        Spacer(Modifier.height(9.dp))
        state.recentDevices.forEach { device ->
            DeviceCard(state, device, subtitle = "${device.id} · ${device.sub}")
            Spacer(Modifier.height(9.dp))
        }

        // 连接请求横幅
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(14.dp))
                .background(MzColors.Amber.copy(alpha = 0.07f))
                .border(1.dp, MzColors.Amber.copy(alpha = 0.25f), RoundedCornerShape(14.dp))
                .clickable { state.openRequestSheet() }
                .padding(horizontal = 12.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconBadge(Icons.Outlined.Shield, tint = MzColors.Amber, size = 32.dp, radius = 10.dp, iconSize = 16.dp)
            Spacer(Modifier.width(10.dp))
            Column(modifier = Modifier.weight(1f)) {
                Text("收到一个连接请求", color = Color(0xFFFFE3B3), fontSize = 11.5.sp, fontWeight = FontWeight.Medium)
                Spacer(Modifier.height(1.dp))
                Text("猫爪平板 · MZ-7A2C · 点击查看确认码", color = Color(0xFFC8A878), fontSize = 10.sp)
            }
            Icon(
                Icons.AutoMirrored.Outlined.KeyboardArrowRight,
                contentDescription = null,
                tint = Color(0xFFC8A878),
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

@Composable
private fun AntiFraudBanner() {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(MzColors.Amber.copy(alpha = 0.07f))
            .border(1.dp, MzColors.Amber.copy(alpha = 0.25f), RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconBadge(Icons.Outlined.Shield, tint = MzColors.Amber, size = 28.dp, radius = 9.dp, iconSize = 14.dp)
        Spacer(Modifier.width(9.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                "防诈骗提示",
                color = Color(0xFFFFE3B3),
                fontSize = 11.sp,
                fontWeight = FontWeight.Medium,
            )
            Spacer(Modifier.height(2.dp))
            Text(
                "公检法、客服、银行不会要求你开启远程控制或共享屏幕；凡要求转账、提供验证码、下载不明 App 的，请立即停止并拨打 96110。",
                color = Color(0xFFC8A878),
                fontSize = 9.5.sp,
                lineHeight = 14.sp,
            )
        }
    }
}

@Composable
private fun HeroCard(state: AppState) {
    val focusManager = LocalFocusManager.current
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(20.dp))
            .background(MzColors.HeroBrush)
            .border(1.dp, Color.White.copy(alpha = 0.1f), RoundedCornerShape(20.dp)),
    ) {
        // 右上角暖橙光晕
        Canvas(modifier = Modifier.matchParentSize()) {
            val center = Offset(size.width, 0f)
            val radius = size.width * 0.58f
            drawCircle(
                brush = Brush.radialGradient(
                    colors = listOf(MzColors.Accent.copy(alpha = 0.2f), MzColors.Accent.copy(alpha = 0f)),
                    center = center,
                    radius = radius,
                ),
                radius = radius,
                center = center,
            )
        }

        Column(modifier = Modifier.padding(18.dp)) {
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(MzColors.Mint.copy(alpha = 0.11f))
                    .border(1.dp, MzColors.Mint.copy(alpha = 0.2f), RoundedCornerShape(999.dp))
                    .padding(horizontal = 8.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    Icons.Outlined.Bolt,
                    contentDescription = null,
                    tint = Color(0xFF9AF3D8),
                    modifier = Modifier.size(11.dp),
                )
                Spacer(Modifier.width(5.dp))
                Text("P2P 直连 · 端到端加密", color = Color(0xFF9AF3D8), fontSize = 9.5.sp)
            }
            Spacer(Modifier.height(10.dp))
            Text(
                "用手机控制你的电脑",
                color = MzColors.Text,
                fontSize = 20.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.height(5.dp))
            Text(
                "填写 Windows 被控端打印的地址（wss:// 直连首次需确认证书指纹）、设备码与临时密码。",
                color = MzColors.Muted,
                fontSize = 11.5.sp,
                lineHeight = 17.sp,
            )
            Spacer(Modifier.height(14.dp))

            MzInput(
                value = state.hostUrl,
                onValueChange = {
                    state.hostUrl = it
                    state.lastResolution = null
                },
                placeholder = "主机地址，如 wss://域名:8443/ws",
                icon = Icons.Outlined.Public,
            )
            val resolution = state.lastResolution
            if (resolution != null) {
                Spacer(Modifier.height(6.dp))
                Text(
                    text = "解析结果 · ${resolution.summary()}",
                    color = MzColors.Dim,
                    fontSize = 10.sp,
                    lineHeight = 14.sp,
                    maxLines = 2,
                    modifier = Modifier.padding(horizontal = 4.dp),
                )
            }
            Spacer(Modifier.height(9.dp))
            MzInput(
                value = state.code,
                onValueChange = { state.code = it },
                placeholder = "输入设备码，如 MZ-8F3K-2Q",
                icon = Icons.Outlined.Monitor,
            )
            Spacer(Modifier.height(9.dp))
            MzInput(
                value = state.pass,
                onValueChange = { state.pass = it },
                placeholder = "临时密码（被控端启动时打印）",
                icon = Icons.Outlined.Lock,
                password = true,
            )
            Spacer(Modifier.height(9.dp))
            MzButton(
                text = if (state.directProbing) "正在解析并探测证书…" else "连接电脑",
                icon = Icons.Outlined.Bolt,
                primary = true,
                onClick = {
                    focusManager.clearFocus()
                    if (!state.directProbing) state.connectRemote()
                },
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(12.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                MzTextButton(
                    text = "扫码连接",
                    icon = Icons.Outlined.QrCodeScanner,
                    fontSize = 11,
                    onClick = { state.navigate(MzScreen.Scanner) },
                )
                Text("·", color = MzColors.Dim, fontSize = 10.sp, modifier = Modifier.padding(horizontal = 8.dp))
                MzTextButton(
                    text = "最近连接",
                    icon = Icons.Outlined.History,
                    fontSize = 11,
                    onClick = { state.navigate(MzScreen.Devices) },
                )
            }
        }
    }
}

@Composable
fun DeviceCard(
    state: AppState,
    device: DeviceItem,
    subtitle: String,
) {
    val iconColor = when (device.os) {
        "linux" -> MzColors.Amber
        "mac" -> Color(0xFFC6B1FF)
        else -> Color(0xFF8DB8FF)
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(16.dp))
            .background(MzColors.Card)
            .border(1.dp, MzColors.Line, RoundedCornerShape(16.dp))
            .padding(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconBadge(Icons.Outlined.Monitor, tint = iconColor, size = 36.dp, radius = 11.dp, iconSize = 17.dp)
        Spacer(Modifier.width(11.dp))
        Column(modifier = Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    device.name,
                    color = MzColors.Text,
                    fontSize = 12.5.sp,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                )
                Spacer(Modifier.width(7.dp))
                StatusPill(if (device.online) "在线" else "离线", online = device.online)
            }
            Spacer(Modifier.height(3.dp))
            Text(
                subtitle,
                color = MzColors.Dim,
                fontSize = 10.sp,
                maxLines = 1,
                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.width(8.dp))
        Box(
            modifier = Modifier
                .size(30.dp)
                .clip(CircleShape)
                .background(MzColors.White04)
                .border(1.dp, MzColors.Line, CircleShape)
                .clickable {
                    state.code = device.id
                    state.connectRemote()
                },
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                Icons.AutoMirrored.Outlined.KeyboardArrowRight,
                contentDescription = null,
                tint = MzColors.Muted,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}
