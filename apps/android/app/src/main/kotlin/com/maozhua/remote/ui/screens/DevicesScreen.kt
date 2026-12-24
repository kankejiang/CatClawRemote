package com.maozhua.remote.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Wifi
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.AppState
import com.maozhua.remote.ui.components.CircleIconButton
import com.maozhua.remote.ui.components.IconBadge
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
                onClick = { state.showToast("添加设备：输入设备码或扫描电脑端二维码") },
            )
        }
        Spacer(Modifier.height(16.dp))

        state.allDevices.forEach { device ->
            DeviceCard(state, device, subtitle = "${device.id} · ${device.sub}")
            Spacer(Modifier.height(9.dp))
        }

        MzButton(
            text = "添加设备",
            icon = Icons.Outlined.Add,
            secondary = true,
            onClick = { state.showToast("添加设备：输入设备码或扫描电脑端二维码") },
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 4.dp),
        )
        Spacer(Modifier.height(16.dp))

        MzSectionTitle("局域网发现", "自动")
        Spacer(Modifier.height(9.dp))
        MzCard(modifier = Modifier.fillMaxWidth(), padding = 14.dp) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                IconBadge(Icons.Outlined.Wifi, tint = MzColors.Mint, size = 36.dp)
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        "扫码或输入设备码添加",
                        color = MzColors.Text,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(Modifier.height(2.dp))
                    Text(
                        "同一局域网内可自动发现已开启被控的电脑",
                        color = MzColors.Dim,
                        fontSize = 10.sp,
                    )
                }
            }
        }
        Spacer(Modifier.width(1.dp))
    }
}
