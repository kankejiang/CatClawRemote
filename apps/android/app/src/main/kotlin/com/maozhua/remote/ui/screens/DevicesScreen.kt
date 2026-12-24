package com.maozhua.remote.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.net.DeviceIdentity
import com.maozhua.remote.state.AppState
import com.maozhua.remote.state.MzScreen
import com.maozhua.remote.ui.components.CircleIconButton
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.components.MzCard
import com.maozhua.remote.ui.components.MzSectionTitle
import com.maozhua.remote.ui.theme.MzColors

@Composable
fun DevicesScreen(state: AppState) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp)
            .padding(top = 8.dp, bottom = 20.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "我的设备",
                color = MzColors.Text,
                fontSize = 18.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.weight(1f))
            CircleIconButton(
                Icons.Outlined.Add,
                onClick = { state.navigate(MzScreen.Home) },
            )
        }
        Spacer(Modifier.height(16.dp))

        val recent = state.recentConnections
        MzSectionTitle("最近连接", if (recent.isEmpty()) "暂无记录" else "${recent.size} 台设备")
        Spacer(Modifier.height(9.dp))
        if (recent.isEmpty()) {
            MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        "暂无最近连接",
                        color = MzColors.Text,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(Modifier.height(3.dp))
                    Text(
                        "在连接页成功连接一台电脑后，会自动记录在这里；点击记录可回填地址和设备码。",
                        color = MzColors.Dim,
                        fontSize = 10.5.sp,
                        lineHeight = 15.sp,
                    )
                }
            }
        } else {
            recent.forEach { connection ->
                DeviceCard(
                    state = state,
                    connection = connection,
                    detail = "${connection.code} · ${connection.url}\n上次连接：${formatLastConnected(connection.lastConnectedAt)}",
                )
                Spacer(Modifier.height(9.dp))
            }
        }
        Spacer(Modifier.height(4.dp))

        MzSectionTitle("已配对电脑", if (state.pairedHosts.isEmpty()) "暂无" else "${state.pairedHosts.size} 台")
        Spacer(Modifier.height(9.dp))
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Column(modifier = Modifier.fillMaxWidth()) {
                if (state.pairedHosts.isEmpty()) {
                    Text(
                        "暂无已配对电脑",
                        color = MzColors.Text,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(Modifier.height(3.dp))
                    Text(
                        "首次连接核对 6 位 SAS 确认码并信任后，会在这里保存主机公钥。",
                        color = MzColors.Dim,
                        fontSize = 10.5.sp,
                        lineHeight = 15.sp,
                    )
                } else {
                    state.pairedHosts.forEachIndexed { index, host ->
                        if (index > 0) Spacer(Modifier.height(8.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    host.name.ifBlank { AppState.DEFAULT_DEVICE_NAME },
                                    color = MzColors.Text,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Medium,
                                )
                                Spacer(Modifier.height(2.dp))
                                val keyId = DeviceIdentity.keyIdForPubkey(host.pubkey) ?: "—"
                                Text(
                                    "公钥标识 $keyId · 配对于 ${formatLastConnected(host.pairedAt)}",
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

        MzButton(
            text = "去连接电脑",
            icon = Icons.Outlined.Add,
            secondary = true,
            onClick = { state.navigate(MzScreen.Home) },
            modifier = Modifier.fillMaxWidth(),
        )
    }
}