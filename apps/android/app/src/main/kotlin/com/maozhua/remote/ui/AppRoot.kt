package com.maozhua.remote.ui

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Monitor
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.maozhua.remote.state.AppState
import com.maozhua.remote.state.MzScreen
import com.maozhua.remote.ui.components.MzBackground
import com.maozhua.remote.ui.components.ToastHost
import com.maozhua.remote.ui.screens.ConnectingOverlay
import com.maozhua.remote.ui.screens.DevicesScreen
import com.maozhua.remote.ui.screens.DirectCertSheet
import com.maozhua.remote.ui.screens.HomeScreen
import com.maozhua.remote.ui.screens.PairingSheet
import com.maozhua.remote.ui.screens.RequestSheet
import com.maozhua.remote.ui.screens.ScannerScreen
import com.maozhua.remote.ui.screens.SessionScreen
import com.maozhua.remote.ui.screens.SettingsScreen
import com.maozhua.remote.ui.theme.MzColors
import kotlinx.coroutines.delay

@Composable
fun MzAppRoot() {
    val appContext = LocalContext.current.applicationContext
    val state = remember { AppState(appContext) }

    // 前后台生命周期 + 网络变化：恢复/断网时触发重连与剪贴板监听切换。
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> state.onAppForeground()
                Lifecycle.Event.ON_STOP -> state.onAppBackground()
                else -> {}
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        val connectivity = appContext.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                state.onNetworkAvailable()
            }

            override fun onLost(network: Network) {
                state.onNetworkLost()
            }
        }
        try {
            connectivity?.registerDefaultNetworkCallback(callback)
        } catch (_: Throwable) {
        }
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            try {
                connectivity?.unregisterNetworkCallback(callback)
            } catch (_: Throwable) {
            }
        }
    }

    // 连接动画：仅用于演示流程（startConnect）；真实连接由 RemoteSession 回调推进。
    LaunchedEffect(state.screen, state.realConnecting) {
        if (state.screen == MzScreen.Connecting && !state.realConnecting) {
            for (step in 1..3) {
                delay(480)
                if (state.screen != MzScreen.Connecting || state.realConnecting) return@LaunchedEffect
                state.connectingStep = step
            }
            delay(460)
            if (state.screen != MzScreen.Connecting || state.realConnecting) return@LaunchedEffect
            state.screen = MzScreen.Session
            state.keyboardVisible = false
            state.showToast("已连接 ${state.deviceName} · P2P 直连 · 12 ms")
        }
    }

    // Toast 自动消失（2.2s）
    val toast = state.toast
    LaunchedEffect(toast?.id) {
        if (toast != null) {
            delay(2200)
            if (state.toast?.id == toast.id) {
                state.toast = null
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(MzColors.Bg),
    ) {
        MzBackground()

        Column(
            modifier = Modifier
                .fillMaxSize()
                .then(if (state.screen == MzScreen.Session) Modifier else Modifier.statusBarsPadding()),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) {
                when (state.screen) {
                    MzScreen.Home -> HomeScreen(state)
                    MzScreen.Devices -> DevicesScreen(state)
                    MzScreen.Settings -> SettingsScreen(state)
                    MzScreen.Scanner -> ScannerScreen(state)
                    MzScreen.Connecting -> ConnectingOverlay(state)
                    MzScreen.Session -> SessionScreen(state)
                }
            }

            if (state.screen == MzScreen.Home ||
                state.screen == MzScreen.Devices ||
                state.screen == MzScreen.Settings
            ) {
                BottomNav(state)
            }
        }

        if (state.requestSheet) {
            RequestSheet(state)
        }

        if (state.pairingDialog != null) {
            PairingSheet(state)
        }

        if (state.directCertDialog != null) {
            DirectCertSheet(state)
        }

        ToastHost(
            toast = state.toast,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .navigationBarsPadding()
                .padding(bottom = 96.dp),
        )
    }
}

@Composable
private fun BottomNav(state: AppState) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(Color(0xFF090D15).copy(alpha = 0.92f)),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(1.dp)
                .background(MzColors.Line),
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .height(64.dp)
                .padding(horizontal = 14.dp),
            horizontalArrangement = Arrangement.SpaceAround,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            NavItem(
                label = "连接",
                icon = Icons.Outlined.Monitor,
                active = state.screen == MzScreen.Home,
                onClick = { state.navigate(MzScreen.Home) },
            )
            NavItem(
                label = "设备",
                icon = Icons.Outlined.Folder,
                active = state.screen == MzScreen.Devices,
                onClick = { state.navigate(MzScreen.Devices) },
            )
            NavItem(
                label = "我的",
                icon = Icons.Outlined.Settings,
                active = state.screen == MzScreen.Settings,
                onClick = { state.navigate(MzScreen.Settings) },
            )
        }
    }
}

@Composable
private fun NavItem(
    label: String,
    icon: ImageVector,
    active: Boolean,
    onClick: () -> Unit,
) {
    val color = if (active) MzColors.Accent2 else MzColors.Dim
    Column(
        modifier = Modifier
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(10.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(icon, contentDescription = label, tint = color, modifier = Modifier.size(22.dp))
        Spacer(Modifier.height(4.dp))
        Text(label, color = color, fontSize = 9.5.sp)
    }
}
