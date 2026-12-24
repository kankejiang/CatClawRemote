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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.net.DirectEndpoint
import com.maozhua.remote.net.DirectTls
import com.maozhua.remote.net.DnsResolution
import com.maozhua.remote.state.AppState
import com.maozhua.remote.state.DirectCertDialog
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.theme.MzColors

/**
 * 直连 WSS 证书确认底部弹层：
 * - 首次连接显示主机、A/AAAA 解析结果与 SHA-256 指纹，用户核对后信任并固定（TOFU）；
 * - 已保存指纹与当前证书不一致时拒绝连接，展示期望/实际指纹，仅允许明确清除旧信任记录。
 */
@Composable
fun DirectCertSheet(state: AppState) {
    val dialog = state.directCertDialog ?: return
    val mismatch = dialog as? DirectCertDialog.Mismatch
    val accent = if (mismatch != null) MzColors.Red else MzColors.Accent

    Box(modifier = Modifier.fillMaxSize()) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color(0xFF03060B).copy(alpha = 0.72f))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                ) { state.cancelDirectCertificate() },
        )

        Column(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .clip(RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp))
                .background(MzColors.SheetBrush)
                .border(
                    width = 1.dp,
                    color = if (mismatch != null) {
                        MzColors.Red.copy(alpha = 0.45f)
                    } else {
                        Color.White.copy(alpha = 0.14f)
                    },
                    shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
                )
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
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
                        imageVector = if (mismatch != null) Icons.Outlined.Warning else Icons.Outlined.Lock,
                        contentDescription = null,
                        tint = accent,
                        modifier = Modifier.size(20.dp),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = if (mismatch != null) "证书指纹已变化，已拒绝连接" else "首次连接 · 确认主机证书指纹",
                        color = MzColors.Text,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    text = if (mismatch != null) {
                        "该主机的证书指纹与已保存记录不一致。可能是中间人攻击，也可能是主机重装或更换了证书，当前已拒绝连接。"
                    } else {
                        "该主机使用自签名证书。请与被控端终端打印的「证书指纹 (SHA-256)」逐位核对，信任后将固定保存（TOFU）。"
                    },
                    color = MzColors.Muted,
                    fontSize = 11.5.sp,
                    lineHeight = 17.sp,
                )
                Spacer(Modifier.height(12.dp))
                EndpointCard(dialog.endpoint, dialog.resolution)
                Spacer(Modifier.height(10.dp))
                if (mismatch != null) {
                    FingerprintCard(
                        label = "已保存的指纹（期望）",
                        hex = mismatch.expectedFingerprint,
                        accent = MzColors.Amber,
                    )
                    Spacer(Modifier.height(8.dp))
                    FingerprintCard(
                        label = "当前证书指纹（实际）",
                        hex = mismatch.actualFingerprint,
                        accent = MzColors.Red,
                    )
                } else {
                    FingerprintCard(
                        label = "证书指纹 (SHA-256)",
                        hex = dialog.actualFingerprint,
                        accent = MzColors.Mint,
                    )
                    Spacer(Modifier.height(10.dp))
                    Text(
                        text = "信任后按 ${dialog.endpoint.tofuKey} 持久保存；后续证书变化会拒绝连接。",
                        color = MzColors.Dim,
                        fontSize = 10.5.sp,
                        lineHeight = 15.sp,
                    )
                }
                Spacer(Modifier.height(16.dp))
                Row(modifier = Modifier.fillMaxWidth()) {
                    if (mismatch != null) {
                        MzButton(
                            text = "关闭",
                            secondary = true,
                            height = 42.dp,
                            onClick = { state.cancelDirectCertificate() },
                            modifier = Modifier.weight(0.8f),
                        )
                        Spacer(Modifier.width(9.dp))
                        MzButton(
                            text = "清除信任记录",
                            danger = true,
                            height = 42.dp,
                            onClick = { state.clearDirectCertificateTrust() },
                            modifier = Modifier.weight(1f),
                        )
                    } else {
                        MzButton(
                            text = "取消",
                            secondary = true,
                            height = 42.dp,
                            onClick = { state.cancelDirectCertificate() },
                            modifier = Modifier.weight(0.8f),
                        )
                        Spacer(Modifier.width(9.dp))
                        MzButton(
                            text = "信任并连接",
                            icon = Icons.Outlined.Check,
                            primary = true,
                            height = 42.dp,
                            onClick = { state.confirmDirectCertificate() },
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun EndpointCard(endpoint: DirectEndpoint, resolution: DnsResolution) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(MzColors.Card)
            .border(1.dp, MzColors.Line, RoundedCornerShape(14.dp))
            .padding(horizontal = 13.dp, vertical = 11.dp),
    ) {
        InfoRow("主机", endpoint.authority)
        Spacer(Modifier.height(6.dp))
        InfoRow("信令", endpoint.url)
        Spacer(Modifier.height(6.dp))
        InfoRow("解析 A", resolution.aRecordsText())
        Spacer(Modifier.height(6.dp))
        InfoRow("解析 AAAA", resolution.aaaaRecordsText())
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
        Text(
            text = label,
            color = MzColors.Dim,
            fontSize = 10.5.sp,
            modifier = Modifier.width(72.dp),
        )
        Text(
            text = value,
            color = MzColors.Text,
            fontSize = 11.sp,
            fontFamily = FontFamily.Monospace,
            lineHeight = 15.sp,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun FingerprintCard(label: String, hex: String, accent: Color) {
    val lines = DirectTls.formatFingerprintLines(hex)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(accent.copy(alpha = 0.07f))
            .border(1.dp, accent.copy(alpha = 0.28f), RoundedCornerShape(14.dp))
            .padding(horizontal = 13.dp, vertical = 11.dp),
    ) {
        Text(label, color = accent, fontSize = 10.5.sp, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(7.dp))
        lines.forEach { line ->
            Text(
                text = line,
                color = Color.White,
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Medium,
                letterSpacing = 0.2.sp,
            )
        }
    }
}
