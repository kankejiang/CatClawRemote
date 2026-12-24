package com.maozhua.remote.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.maozhua.remote.state.ToastMsg
import com.maozhua.remote.ui.theme.MzColors
import com.maozhua.remote.ui.theme.MzType
import kotlin.math.sin

/** 全局深色背景：深蓝黑底 + 橙/蓝光晕 + 低透明网格。 */
@Composable
fun MzBackground(modifier: Modifier = Modifier) {
    Canvas(modifier.fillMaxSize()) {
        drawRect(MzColors.Bg)

        fun glow(center: Offset, radius: Float, color: Color) {
            drawRect(
                brush = Brush.radialGradient(
                    colors = listOf(color, color.copy(alpha = 0f)),
                    center = center,
                    radius = radius,
                ),
                size = size,
            )
        }

        glow(
            Offset(size.width * 0.12f, -size.height * 0.06f),
            size.width * 0.82f,
            MzColors.Accent.copy(alpha = 0.16f),
        )
        glow(
            Offset(size.width * 0.92f, size.height * 1.08f),
            size.width * 0.82f,
            Color(0xFF4078FF).copy(alpha = 0.16f),
        )
        glow(
            Offset(size.width * 0.58f, size.height * 0.30f),
            size.width * 0.5f,
            MzColors.Mint.copy(alpha = 0.055f),
        )

        val step = 44.dp.toPx()
        val gridColor = Color.White.copy(alpha = 0.022f)
        var x = 0f
        while (x < size.width) {
            drawLine(gridColor, Offset(x, 0f), Offset(x, size.height), strokeWidth = 1f)
            x += step
        }
        var y = 0f
        while (y < size.height) {
            drawLine(gridColor, Offset(0f, y), Offset(size.width, y), strokeWidth = 1f)
            y += step
        }
    }
}

/** 猫爪印记（32×32 视窗）矢量绘制。 */
@Composable
fun PawMark(size: Dp, color: Color = Color.White) {
    Canvas(modifier = Modifier.size(size)) {
        val s = this.size.minDimension / 32f
        scale(scale = s, pivot = Offset.Zero) {
            val pad = Path().apply {
                moveTo(16f, 14.2f)
                cubicTo(19.8f, 14.2f, 24.6f, 18.8f, 24.6f, 23.1f)
                cubicTo(24.6f, 25.8f, 22.4f, 27.3f, 19.8f, 27.3f)
                cubicTo(18.1f, 27.3f, 17.0f, 26.5f, 16.0f, 26.5f)
                cubicTo(15.0f, 26.5f, 13.9f, 27.3f, 12.2f, 27.3f)
                cubicTo(9.6f, 27.3f, 7.4f, 25.8f, 7.4f, 23.1f)
                cubicTo(7.4f, 18.8f, 12.2f, 14.2f, 16.0f, 14.2f)
                close()
            }
            drawPath(pad, color)

            fun toe(cx: Float, cy: Float, rx: Float, ry: Float, deg: Float) {
                rotate(degrees = deg, pivot = Offset(cx, cy)) {
                    drawOval(
                        color = color,
                        topLeft = Offset(cx - rx, cy - ry),
                        size = androidx.compose.ui.geometry.Size(rx * 2, ry * 2),
                    )
                }
            }

            toe(7.2f, 10.6f, 2.6f, 3.4f, -22f)
            toe(13.2f, 6.8f, 2.5f, 3.5f, -8f)
            toe(19.4f, 6.8f, 2.5f, 3.5f, 8f)
            toe(25.2f, 10.8f, 2.6f, 3.4f, 22f)
        }
    }
}

/** 品牌 Logo 方块（橙色渐变 + 猫爪）。 */
@Composable
fun PawLogo(
    size: Dp = 34.dp,
    radius: Dp = size * 0.32f,
    withShadow: Boolean = true,
) {
    val shape = RoundedCornerShape(radius)
    var modifier = Modifier.size(size)
    if (withShadow) {
        modifier = modifier.shadow(
            elevation = 10.dp,
            shape = shape,
            clip = false,
            ambientColor = Color(0xFFFF6838).copy(alpha = 0.3f),
            spotColor = Color(0xFFFF6838).copy(alpha = 0.35f),
        )
    }
    Box(
        modifier = modifier
            .clip(shape)
            .background(MzColors.BrandBrush),
        contentAlignment = Alignment.Center,
    ) {
        PawMark(size = size * 0.58f)
    }
}

/** 圆形图标按钮（34dp 默认）。 */
@Composable
fun CircleIconButton(
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = 34.dp,
    iconSize: Dp = 15.dp,
    tint: Color = MzColors.Muted,
) {
    Box(
        modifier = modifier
            .size(size)
            .clip(CircleShape)
            .background(MzColors.White04)
            .border(1.dp, MzColors.Line, CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(iconSize))
    }
}

/** 图标徽章（圆角方块 + 着色图标）。 */
@Composable
fun IconBadge(
    icon: ImageVector,
    tint: Color,
    modifier: Modifier = Modifier,
    size: Dp = 36.dp,
    radius: Dp = 11.dp,
    iconSize: Dp = 18.dp,
) {
    Box(
        modifier = modifier
            .size(size)
            .clip(RoundedCornerShape(radius))
            .background(tint.copy(alpha = 0.12f)),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(iconSize))
    }
}

/** 状态胶囊（在线 / 离线）。 */
@Composable
fun StatusPill(text: String, online: Boolean = true) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(if (online) MzColors.Mint.copy(alpha = 0.13f) else Color.White.copy(alpha = 0.06f))
            .padding(horizontal = 7.dp, vertical = 2.dp),
    ) {
        Text(
            text = text,
            color = if (online) MzColors.Mint else MzColors.Dim,
            fontSize = 10.sp,
            lineHeight = 13.sp,
        )
    }
}

/** 通用按钮（主按钮 / 普通 / 次要 / 危险）。 */
@Composable
fun MzButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    primary: Boolean = false,
    secondary: Boolean = false,
    danger: Boolean = false,
    ghost: Boolean = false,
    height: Dp = 44.dp,
    radius: Dp = 13.dp,
    fontSize: Int = 13,
) {
    val shape = RoundedCornerShape(radius)
    val contentColor = when {
        danger -> Color(0xFFFFB3BA)
        else -> MzColors.Text
    }
    var boxModifier = modifier
        .height(height)
    if (primary) {
        boxModifier = boxModifier.shadow(
            elevation = 12.dp,
            shape = shape,
            clip = false,
            ambientColor = Color(0xFFFF6838).copy(alpha = 0.28f),
            spotColor = Color(0xFFFF6838).copy(alpha = 0.32f),
        )
    }
    val bgColor = when {
        secondary -> Color.White.copy(alpha = 0.055f)
        danger -> MzColors.Red.copy(alpha = 0.08f)
        ghost -> Color.Transparent
        else -> MzColors.White04
    }
    boxModifier = boxModifier
        .clip(shape)
        .background(
            brush = if (primary) MzColors.PrimaryBrush else SolidColor(bgColor),
            shape = shape,
        )
        .border(
            width = 1.dp,
            color = when {
                primary -> Color.Transparent
                danger -> MzColors.Red.copy(alpha = 0.3f)
                secondary || !ghost -> MzColors.Line2
                else -> MzColors.Line2
            },
            shape = shape,
        )
        .clickable(onClick = onClick)

    Row(
        modifier = boxModifier.padding(horizontal = 14.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = contentColor,
                modifier = Modifier.size(16.dp),
            )
            Spacer(Modifier.width(8.dp))
        }
        Text(
            text = text,
            color = contentColor,
            fontSize = fontSize.sp,
            fontWeight = if (primary) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** 无边框文字按钮（链接风格）。 */
@Composable
fun MzTextButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    color: Color = MzColors.Muted,
    fontSize: Int = 11,
) {
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(14.dp))
            Spacer(Modifier.width(5.dp))
        }
        Text(text, color = color, fontSize = fontSize.sp)
    }
}

/** 开关（42×24，橙色渐变开启态）。 */
@Composable
fun MzSwitch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val offset by animateDpAsState(targetValue = if (checked) 18.dp else 0.dp, label = "switch")
    Box(
        modifier = modifier
            .size(width = 42.dp, height = 24.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(
                brush = if (checked) MzColors.PrimaryBrush else SolidColor(Color.White.copy(alpha = 0.12f)),
                shape = RoundedCornerShape(999.dp),
            )
            .clickable(onClick = { onCheckedChange(!checked) })
            .padding(3.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            modifier = Modifier
                .padding(start = offset)
                .size(18.dp)
                .shadow(3.dp, CircleShape, clip = false)
                .background(Color.White, CircleShape),
        )
    }
}

/** 分段选择器。 */
@Composable
fun MzSegmented(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
) {
    val outerRadius = if (compact) 9.dp else 10.dp
    val innerRadius = if (compact) 7.dp else 8.dp
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(outerRadius))
            .background(MzColors.InputBg)
            .border(1.dp, MzColors.Line, RoundedCornerShape(outerRadius))
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        options.forEach { (value, label) ->
            val active = selected == value
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(innerRadius))
                    .background(if (active) MzColors.Accent.copy(alpha = if (compact) 0.2f else 0.18f) else Color.Transparent)
                    .clickable(onClick = { onSelect(value) })
                    .padding(
                        horizontal = if (compact) 8.dp else 11.dp,
                        vertical = if (compact) 5.dp else 6.dp,
                    ),
            ) {
                Text(
                    text = label,
                    color = if (active) Color.White else MzColors.Muted,
                    fontSize = (if (compact) 10f else 11.5f).sp,
                    fontWeight = if (active) FontWeight.Medium else FontWeight.Normal,
                    maxLines = 1,
                )
            }
        }
    }
}

/** 输入框（44dp，聚焦时橙色描边）。 */
@Composable
fun MzInput(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    password: Boolean = false,
    numeric: Boolean = false,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val focused by interactionSource.collectIsFocusedAsState()
    val shape = RoundedCornerShape(12.dp)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .height(44.dp)
            .clip(shape)
            .background(MzColors.InputBg)
            .border(
                width = 1.dp,
                color = if (focused) MzColors.Accent.copy(alpha = 0.55f) else MzColors.Line2,
                shape = shape,
            )
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = MzColors.Dim, modifier = Modifier.size(15.dp))
            Spacer(Modifier.width(9.dp))
        }
        Box(modifier = Modifier.weight(1f)) {
            if (value.isEmpty()) {
                Text(
                    text = placeholder,
                    color = Color(0xFF566276),
                    fontSize = 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = true,
                textStyle = TextStyle(color = Color.White, fontSize = 13.sp),
                cursorBrush = SolidColor(MzColors.Accent),
                visualTransformation = if (password) PasswordVisualTransformation() else VisualTransformation.None,
                keyboardOptions = KeyboardOptions(
                    keyboardType = when {
                        password && numeric -> KeyboardType.NumberPassword
                        password -> KeyboardType.Password
                        numeric -> KeyboardType.Number
                        else -> KeyboardType.Text
                    },
                ),
                interactionSource = interactionSource,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

/** 面板标题行。 */
@Composable
fun MzSectionTitle(title: String, trailing: String? = null) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(title, color = MzColors.Text, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
        if (trailing != null) {
            Text(trailing, color = MzColors.Dim, fontSize = 10.sp, fontWeight = FontWeight.Normal)
        }
    }
}

/** 设置行：标题 + 说明 + 右侧控件（带底部分割线）。 */
@Composable
fun MzSettingRow(
    title: String,
    subtitle: String,
    trailing: @Composable () -> Unit,
    divider: Boolean = true,
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 9.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(title, color = MzColors.Text, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                Spacer(Modifier.height(2.dp))
                Text(subtitle, color = MzColors.Dim, fontSize = 10.sp, lineHeight = 14.sp)
            }
            Spacer(Modifier.width(12.dp))
            trailing()
        }
        if (divider) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(1.dp)
                    .background(MzColors.Line),
            )
        }
    }
}

/** SAS 6 位确认码容器。 */
@Composable
fun SasBox(
    code: String,
    modifier: Modifier = Modifier,
    hint: String = "SAS 确认码 · 60 秒内有效",
) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(MzColors.Accent.copy(alpha = 0.07f))
            .border(1.dp, MzColors.Accent.copy(alpha = 0.25f), RoundedCornerShape(14.dp))
            .padding(16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(hint, color = MzColors.Muted, fontSize = 11.sp)
        Spacer(Modifier.height(8.dp))
        Text(
            text = code,
            style = MzType.mono(size = 30, color = Color.White, weight = FontWeight.SemiBold, letterSpacing = 8f),
        )
    }
}

/** 连接雷达动画（扩散光环 + 呼吸猫爪核心）。 */
@Composable
fun RadarPulse(size: Dp = 110.dp, coreSize: Dp = 54.dp) {
    val transition = rememberInfiniteTransition(label = "radar")
    val progress by transition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 2000, easing = LinearEasing),
            repeatMode = RepeatMode.Restart,
        ),
        label = "radarProgress",
    )
    val breathe = 1f + 0.06f * sin(progress * 6.2831853f)

    Box(modifier = Modifier.size(size), contentAlignment = Alignment.Center) {
        // 扩散光环
        Canvas(modifier = Modifier.size(size)) {
            for (i in 0..1) {
                val t = (progress + i * 0.5f) % 1f
                val ringScale = 0.55f + t * 0.7f
                val ringAlpha = ((1f - t) * 0.9f).coerceIn(0f, 1f)
                val radius = (this.size.minDimension - 16.dp.toPx()) / 2f * ringScale
                drawCircle(
                    color = MzColors.Accent.copy(alpha = 0.5f * ringAlpha),
                    radius = radius,
                    style = Stroke(width = 1.dp.toPx()),
                )
            }
        }
        Box(
            modifier = Modifier.graphicsLayer {
                scaleX = breathe
                scaleY = breathe
            },
        ) {
            PawLogo(size = coreSize, radius = coreSize * 0.31f)
        }
    }
}

/** 底部 Toast 条（带淡入淡出/上滑动画）。 */
@Composable
fun BoxScope.ToastHost(toast: ToastMsg?, modifier: Modifier = Modifier) {
    AnimatedVisibility(
        visible = toast != null,
        enter = fadeIn(tween(180)) + slideInVertically(tween(220)) { it / 2 },
        exit = fadeOut(tween(220)) + slideOutVertically(tween(220)) { it / 3 },
        modifier = modifier,
    ) {
        val msg = toast ?: return@AnimatedVisibility
        Row(
            modifier = Modifier
                .padding(horizontal = 20.dp)
                .shadow(14.dp, RoundedCornerShape(11.dp), clip = false)
                .clip(RoundedCornerShape(11.dp))
                .background(MzColors.Panel2.copy(alpha = 0.94f))
                .border(1.dp, MzColors.Line2, RoundedCornerShape(11.dp))
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                imageVector = Icons.Outlined.Check,
                contentDescription = null,
                tint = MzColors.Mint,
                modifier = Modifier.size(15.dp),
            )
            Spacer(Modifier.width(8.dp))
            Text(msg.text, color = Color(0xFFF1F5FB), fontSize = 12.5.sp)
        }
    }
}

/** 圆角面板容器。 */
@Composable
fun MzCard(
    modifier: Modifier = Modifier,
    radius: Dp = 16.dp,
    padding: Dp = 14.dp,
    content: @Composable BoxScope.() -> Unit,
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(radius))
            .background(MzColors.Card)
            .border(1.dp, MzColors.Line, RoundedCornerShape(radius))
            .padding(padding),
        content = content,
    )
}
