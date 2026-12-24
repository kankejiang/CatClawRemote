package com.maozhua.remote.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** 猫爪远程 Android 端配色（对齐 design/maozhua-ui-demo.html）。 */
object MzColors {
    val Bg = Color(0xFF070B12)
    val Panel = Color(0xFF0E141F)
    val Panel2 = Color(0xFF121A28)
    val Panel3 = Color(0xFF182235)
    val Text = Color(0xFFEDF2FA)
    val Muted = Color(0xFF8D9BB0)
    val Dim = Color(0xFF5F6D82)
    val Accent = Color(0xFFFF7A45)
    val Accent2 = Color(0xFFFFB057)
    val Mint = Color(0xFF39D8AA)
    val Blue = Color(0xFF5A9BFF)
    val Red = Color(0xFFFF5F6E)
    val Amber = Color(0xFFFFC45C)

    val Line = Color.White.copy(alpha = 0.075f)
    val Line2 = Color.White.copy(alpha = 0.14f)
    val White06 = Color.White.copy(alpha = 0.06f)
    val White05 = Color.White.copy(alpha = 0.05f)
    val White04 = Color.White.copy(alpha = 0.04f)
    val White03 = Color.White.copy(alpha = 0.03f)
    val Card = Color.White.copy(alpha = 0.032f)
    val InputBg = Color(0xFF05090F).copy(alpha = 0.62f)

    val BrandBrush = Brush.linearGradient(listOf(Color(0xFFFF9B55), Color(0xFFFF6038)))
    val PrimaryBrush = Brush.linearGradient(listOf(Color(0xFFFF9454), Color(0xFFFF623A)))
    val HeroBrush = Brush.linearGradient(
        listOf(Color.White.copy(alpha = 0.07f), Color.White.copy(alpha = 0.02f)),
    )
    val ProfileBrush = Brush.linearGradient(
        listOf(Color(0xFFFF7A45).copy(alpha = 0.14f), Color.White.copy(alpha = 0.03f)),
    )
    val SheetBrush = Brush.linearGradient(listOf(Color(0xFF172132), Color(0xFF0D131E)))
}

object MzType {
    fun mono(
        size: Int = 12,
        color: Color = MzColors.Text,
        weight: FontWeight = FontWeight.Normal,
        letterSpacing: Float = 0f,
    ) = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontSize = size.sp,
        color = color,
        fontWeight = weight,
        letterSpacing = letterSpacing.sp,
    )
}

private val MzColorScheme = darkColorScheme(
    primary = MzColors.Accent,
    secondary = MzColors.Accent2,
    background = MzColors.Bg,
    surface = MzColors.Panel,
    onBackground = MzColors.Text,
    onSurface = MzColors.Text,
    error = MzColors.Red,
)

@Composable
fun MzTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = MzColorScheme,
        typography = Typography(),
        content = content,
    )
}
