package com.maozhua.remote.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.net.DeviceIdentity
import com.maozhua.remote.state.AppState
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.components.SasBox
import com.maozhua.remote.ui.theme.MzColors

/**
 * 首次配对 SAS 6 位确认码弹层（T6.2）：
 * - answer 验签通过并算出 SAS 后，若主机公钥未在配对记录中则展示；
 * - 用户与被控端终端显示的 6 位确认码核对一致后点击「信任此设备」，记录主机公钥并继续建连；
 * - 取消/点击遮罩发送 `session_end{reason:"user_rejected"}` 并结束会话。
 */
@Composable
fun PairingSheet(state: AppState) {
    val dialog = state.pairingDialog ?: return
    val keyId = DeviceIdentity.keyIdForPubkey(dialog.peerPubkey) ?: "—"

    Box(modifier = Modifier.fillMaxSize()) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color(0xFF03060B).copy(alpha = 0.72f))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                ) { state.confirmPairing(trust = false) },
        )

        Column(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .clip(RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp))
                .background(MzColors.SheetBrush)
                .border(
                    width = 1.dp,
                    color = Color.White.copy(alpha = 0.14f),
                    shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
                )
                .navigationBarsPadding()
                .padding(start = 20.dp, end = 20.dp, top = 10.dp, bottom = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(
                modifier = Modifier
                    .size(width = 38.dp, height = 4.dp)
                    .clip(RoundedCornerShape(99.dp))
                    .background(Color.White.copy(alpha = 0.2f)),
            )
            Spacer(Modifier.height(16.dp))
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(
                        imageVector = Icons.Outlined.Lock,
                        contentDescription = null,
                        tint = MzColors.Accent,
                        modifier = Modifier.size(20.dp),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = "首次配对 · 核对确认码",
                        color = MzColors.Text,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    text = "与「${dialog.peerName}」首次建立加密连接。请核对被控端终端显示的 6 位 SAS 确认码，一致后点击「信任此设备」；信任后重连无需再次确认。",
                    color = MzColors.Muted,
                    fontSize = 11.5.sp,
                    lineHeight = 17.sp,
                )
                SasBox(
                    code = dialog.formattedSas,
                    hint = "SAS 确认码 · 请与被控端终端显示核对一致",
                    modifier = Modifier.padding(top = 14.dp),
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = "主机公钥标识 $keyId · DTLS 指纹签名已校验通过",
                    color = MzColors.Dim,
                    fontSize = 10.5.sp,
                )
                Spacer(Modifier.height(16.dp))
                Row(modifier = Modifier.fillMaxWidth()) {
                    MzButton(
                        text = "取消",
                        secondary = true,
                        height = 42.dp,
                        onClick = { state.confirmPairing(trust = false) },
                        modifier = Modifier.weight(0.8f),
                    )
                    Spacer(Modifier.width(9.dp))
                    MzButton(
                        text = "信任此设备",
                        icon = Icons.Outlined.Check,
                        primary = true,
                        height = 42.dp,
                        onClick = { state.confirmPairing(trust = true) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}
