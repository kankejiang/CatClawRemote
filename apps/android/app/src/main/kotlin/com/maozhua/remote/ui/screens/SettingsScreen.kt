package com.maozhua.remote.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.AppState
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.components.MzCard
import com.maozhua.remote.ui.components.MzSegmented
import com.maozhua.remote.ui.components.MzSettingRow
import com.maozhua.remote.ui.components.MzSwitch
import com.maozhua.remote.ui.components.PawLogo
import com.maozhua.remote.ui.theme.MzColors
import java.util.Locale

@Composable
fun SettingsScreen(state: AppState) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp)
            .padding(top = 8.dp, bottom = 20.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "我的",
                color = MzColors.Text,
                fontSize = 18.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.weight(1f))
            Text("Android 0.1.0", color = MzColors.Dim, fontSize = 10.5.sp)
        }
        Spacer(Modifier.height(16.dp))

        // 账号卡片
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .background(MzColors.ProfileBrush)
                .border(1.dp, MzColors.Accent.copy(alpha = 0.18f), RoundedCornerShape(16.dp))
                .padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            PawLogo(size = 42.dp, radius = 13.dp)
            Spacer(Modifier.width(12.dp))
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    "猫爪远程 · Android",
                    color = MzColors.Text,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Spacer(Modifier.height(3.dp))
                Text("MIT 开源 · 不采集桌面内容", color = MzColors.Muted, fontSize = 10.5.sp)
            }
        }
        Spacer(Modifier.height(14.dp))

        // 画质与触控
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                MzSettingRow(
                    title = "画质模式",
                    subtitle = "会话中可点左上角 HUD 实时切换",
                    trailing = {
                        MzSegmented(
                            options = listOf("auto" to "自动", "hd" to "高清", "smooth" to "流畅"),
                            selected = state.quality,
                            onSelect = { state.selectQuality(it) },
                            compact = true,
                        )
                    },
                )
                MzSettingRow(
                    title = "剪贴板同步",
                    subtitle = "手机与电脑双向同步纯文本（单条最多 8000 字）",
                    trailing = {
                        MzSwitch(state.clipboardSync, onCheckedChange = { state.updateClipboardSync(it) })
                    },
                    divider = false,
                )
            }
        }
        Spacer(Modifier.height(12.dp))

        // 触控板手感
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Text(
                    "触控板手感",
                    color = MzColors.Text,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.height(2.dp))
                Text(
                    "只影响手机触控板模式，不改动远端鼠标设置",
                    color = MzColors.Dim,
                    fontSize = 10.sp,
                )
                Spacer(Modifier.height(10.dp))
                SensitivityRow(
                    title = "光标灵敏度",
                    value = state.cursorSensitivity,
                    onChange = { state.cursorSensitivity = it },
                )
                Spacer(Modifier.height(6.dp))
                SensitivityRow(
                    title = "双指滚动速度",
                    value = state.scrollSensitivity,
                    onChange = { state.scrollSensitivity = it },
                )
            }
        }
        Spacer(Modifier.height(12.dp))

        // 常亮
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                MzSettingRow(
                    title = "保持屏幕常亮",
                    subtitle = "远程会话期间不熄屏",
                    trailing = { MzSwitch(state.keepAwake, onCheckedChange = { state.keepAwake = it }) },
                    divider = false,
                )
            }
        }
        Spacer(Modifier.height(12.dp))

        // 已配对设备（T6.2）
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Text(
                    "已配对设备",
                    color = MzColors.Text,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium,
                )
                Spacer(Modifier.height(2.dp))
                Text(
                    "首次配对核对 SAS 后保存；已配对设备重连无需再次确认",
                    color = MzColors.Dim,
                    fontSize = 10.sp,
                )
                Spacer(Modifier.height(8.dp))
                if (state.pairedHosts.isEmpty()) {
                    Text("暂无已配对设备", color = MzColors.Dim, fontSize = 10.5.sp)
                } else {
                    state.pairedHosts.forEach { host ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    host.name,
                                    color = MzColors.Text,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Medium,
                                )
                                Spacer(Modifier.height(2.dp))
                                Text(
                                    "SAS ${host.lastSas} · 公钥 ${host.pubkey.take(12)}…",
                                    color = MzColors.Dim,
                                    fontSize = 10.sp,
                                )
                            }
                            MzButton(
                                text = "忘记",
                                secondary = true,
                                height = 30.dp,
                                radius = 9.dp,
                                fontSize = 11,
                                onClick = { state.forgetPairedHost(host.pubkey) },
                            )
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(12.dp))

        // 防诈骗提示（T6.5）
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(
                        Icons.Outlined.Shield,
                        contentDescription = null,
                        tint = MzColors.Amber,
                        modifier = Modifier.size(16.dp),
                    )
                    Spacer(Modifier.width(6.dp))
                    Text(
                        "防诈骗提示",
                        color = MzColors.Text,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    "• 公检法、客服、银行、刷单/投资平台不会要求你开启远程控制或屏幕共享。\n" +
                        "• 凡要求转账、提供短信验证码、下载不明 App 或一直保持通话的，请立即挂断并拨打 96110。\n" +
                        "• 仅在你本人知情并同意时点击「信任此设备」；SAS 确认码不一致时切勿信任。",
                    color = MzColors.Muted,
                    fontSize = 10.5.sp,
                    lineHeight = 16.sp,
                )
            }
        }
        Spacer(Modifier.height(12.dp))

        // 隐私与关于
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                MzSettingRow(
                    title = "隐私与安全",
                    subtitle = "端到端加密 · 本地保存身份/配对 · 不采集业务数据",
                    trailing = {
                        Icon(
                            Icons.Outlined.Shield,
                            contentDescription = null,
                            tint = MzColors.Muted,
                            modifier = Modifier.size(16.dp),
                        )
                    },
                )
                MzSettingRow(
                    title = "关于猫爪远程",
                    subtitle = "v0.1.0 技术预览",
                    trailing = {
                        Icon(
                            Icons.Outlined.Info,
                            contentDescription = null,
                            tint = MzColors.Muted,
                            modifier = Modifier.size(16.dp),
                        )
                    },
                    divider = false,
                )
            }
        }
    }
}

@Composable
private fun SensitivityRow(
    title: String,
    value: Float,
    onChange: (Float) -> Unit,
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, color = MzColors.Text, fontSize = 11.sp)
            Spacer(Modifier.weight(1f))
            Text(
                String.format(Locale.US, "%.2f×", value),
                color = MzColors.Muted,
                fontSize = 10.sp,
            )
        }
        Slider(
            value = value,
            onValueChange = { onChange(it.coerceIn(0.5f, 2f)) },
            valueRange = 0.5f..2f,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}
