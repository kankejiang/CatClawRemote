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
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.AppState
import com.maozhua.remote.ui.components.MzButton
import com.maozhua.remote.ui.components.SasBox
import com.maozhua.remote.ui.theme.MzColors

/** 收到连接请求底部弹层（SAS 确认码）。 */
@Composable
fun RequestSheet(state: AppState) {
    Box(modifier = Modifier.fillMaxSize()) {
        // 遮罩：点击空白处拒绝
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color(0xFF03060B).copy(alpha = 0.7f))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                ) { state.closeRequestSheet(accepted = false) },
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
                Text(
                    "收到连接请求",
                    color = MzColors.Text,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Spacer(Modifier.height(5.dp))
                Text(
                    text = buildAnnotatedString {
                        append("设备 ")
                        withStyle(SpanStyle(color = Color.White, fontWeight = FontWeight.SemiBold)) {
                            append("猫爪平板")
                        }
                        append("（")
                        withStyle(
                            SpanStyle(
                                fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                                fontSize = 12.sp,
                                color = MzColors.Muted,
                            ),
                        ) {
                            append("MZ-7A2C")
                        }
                        append("）正在请求控制 ")
                        withStyle(SpanStyle(color = Color.White, fontWeight = FontWeight.SemiBold)) {
                            append("Windows 工作站")
                        }
                        append("。\n请与对方核对下方 6 位确认码。")
                    },
                    color = MzColors.Muted,
                    fontSize = 11.5.sp,
                    lineHeight = 18.sp,
                )
                SasBox("729 416", modifier = Modifier.padding(top = 14.dp))
                Spacer(Modifier.height(16.dp))
                Row(modifier = Modifier.fillMaxWidth()) {
                    MzButton(
                        text = "拒绝",
                        secondary = true,
                        height = 42.dp,
                        onClick = { state.closeRequestSheet(accepted = false) },
                        modifier = Modifier.weight(0.8f),
                    )
                    Spacer(Modifier.width(9.dp))
                    MzButton(
                        text = "接受连接",
                        icon = Icons.Outlined.Check,
                        primary = true,
                        height = 42.dp,
                        onClick = { state.closeRequestSheet(accepted = true) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}
