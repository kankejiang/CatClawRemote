package com.maozhua.remote

import android.graphics.Color
import android.os.Bundle
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.maozhua.remote.state.RemoteScrollBridge
import com.maozhua.remote.ui.MzAppRoot
import com.maozhua.remote.ui.theme.MzTheme

class MainActivity : ComponentActivity() {
    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_SCROLL) {
            val dx = ev.getAxisValue(MotionEvent.AXIS_HSCROLL)
            val dy = ev.getAxisValue(MotionEvent.AXIS_VSCROLL)
            if (dx != 0f || dy != 0f) {
                val handler = RemoteScrollBridge.onScroll
                if (handler != null && handler(dx, dy)) return true
            }
        }
        return super.dispatchGenericMotionEvent(ev)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        setContent {
            MzTheme {
                MzAppRoot()
            }
        }
    }
}
