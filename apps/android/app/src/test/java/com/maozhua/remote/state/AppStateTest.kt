package com.maozhua.remote.state

import com.maozhua.remote.net.InMemoryPairingStore
import com.maozhua.remote.net.InMemoryRecentConnectionStore
import com.maozhua.remote.net.PairedHost
import com.maozhua.remote.net.RemoteMonitor
import com.maozhua.remote.net.RecentConnection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppStateTest {
    @Test
    fun newState_hasEmptyInputsAndNoDemoHistory() {
        val state = AppState()
        assertEquals("", state.hostAddress)
        assertEquals("", state.connectCode)
        assertFalse(state.waitingForHost)
        assertEquals(0, state.fileQueueCount)
        assertFalse(state.fileScanning)
        assertTrue(state.recentConnections.isEmpty())
        assertTrue(state.pairedHosts.isEmpty())
    }

    @Test
    fun reconnectDelay_fastPhaseThenOfflineWait() {
        assertEquals(1_500L, AppState.reconnectDelayMs(1, waitingForHost = false))
        assertEquals(4_500L, AppState.reconnectDelayMs(3, waitingForHost = false))
        assertEquals(5_000L, AppState.reconnectDelayMs(10, waitingForHost = false))
        assertEquals(10_000L, AppState.reconnectDelayMs(4, waitingForHost = true))
        assertEquals(15_000L, AppState.reconnectDelayMs(5, waitingForHost = true))
        assertEquals(30_000L, AppState.reconnectDelayMs(20, waitingForHost = true))
    }

    @Test
    fun cancelWaitingForHost_returnsHomeAndClearsState() {
        val state = AppState()
        state.waitingForHost = true
        state.cancelWaitingForHost()
        assertFalse(state.waitingForHost)
        assertEquals(MzScreen.Home, state.screen)
    }

    @Test
    fun recentConnection_prefillsAddressOnly_andSelectClearsCode() {
        val store = InMemoryRecentConnectionStore()
        store.remember(
            RecentConnection("ws://192.168.1.10:8080/ws", "办公室电脑", 1000L),
        )
        val state = AppState(recentStoreOverride = store)
        assertEquals("ws://192.168.1.10:8080/ws", state.hostAddress)
        assertEquals("", state.connectCode)
        assertEquals(1, state.recentConnections.size)

        state.hostAddress = ""
        state.connectCode = "123456"
        state.selectRecentConnection(state.recentConnections.first())
        assertEquals("ws://192.168.1.10:8080/ws", state.hostAddress)
        assertEquals("", state.connectCode)
        assertEquals(MzScreen.Home, state.screen)
        assertEquals("已填入 办公室电脑，请输入连接码后连接", state.toast?.text)
    }

    @Test
    fun recentConnectionStore_dedupesByAddressAndKeepsNewest() {
        val store = InMemoryRecentConnectionStore()
        for (i in 1..10) {
            store.remember(RecentConnection("ws://10.0.0.$i:8080/ws", "电脑 $i", i.toLong()))
        }
        store.remember(RecentConnection("ws://10.0.0.3:8080/ws", "电脑 3 新", 99L))
        val list = store.list()
        assertEquals(8, list.size)
        assertEquals("ws://10.0.0.3:8080/ws", list.first().url)
        assertEquals("电脑 3 新", list.first().name)
        assertEquals(99L, list.first().lastConnectedAt)
        assertEquals(1, list.count { it.url == "ws://10.0.0.3:8080/ws" })
    }

    @Test
    fun connectRemote_validatesAddressAndConnectionCode() {
        val state = AppState()
        state.connectRemote()
        assertEquals("请填写被控电脑的 IP/域名和连接码", state.toast?.text)

        state.hostAddress = "10.0.0.110"
        state.connectCode = "12345"
        state.connectRemote()
        assertEquals("连接码应为 6 位数字，或 MZP1. 开头的加密永久连接码", state.toast?.text)

        state.connectCode = "123456"
        state.connectRemote()
        assertEquals("当前环境无法建立连接", state.toast?.text)

        val permanent = "MZP1." + "A".repeat(100)
        assertTrue(AppState.isValidConnectionCode(permanent))
        assertTrue(AppState.isValidConnectionCode("123456"))
        assertFalse(AppState.isValidConnectionCode("MZP1.short"))
        assertFalse(AppState.isValidConnectionCode("MZP1." + "A".repeat(600)))
        state.connectCode = permanent
        state.connectRemote()
        assertEquals("当前环境无法建立连接", state.toast?.text)
    }

    @Test
    fun sendKey_withModifiers_combinesAndClears() {
        val state = AppState()
        state.toggleMod("Ctrl")
        state.toggleMod("Alt")
        state.sendKey("c")
        assertEquals("发送按键：Ctrl + Alt + c", state.toast?.text)
        assertTrue(state.mods.isEmpty())
    }

    @Test
    fun toggleMod_togglesOff() {
        val state = AppState()
        state.toggleMod("Win")
        assertTrue(state.mods.contains("Win"))
        state.toggleMod("Win")
        assertFalse(state.mods.contains("Win"))
    }

    @Test
    fun disconnect_returnsHome_andClearsKeyboardAndMods() {
        val state = AppState()
        state.screen = MzScreen.Session
        state.deviceName = "办公室电脑"
        state.keyboardVisible = true
        state.toggleMod("Ctrl")
        state.disconnect()
        assertEquals(MzScreen.Home, state.screen)
        assertFalse(state.keyboardVisible)
        assertTrue(state.mods.isEmpty())
        assertEquals("已断开与 办公室电脑 的连接", state.toast?.text)
    }

    @Test
    fun displayToRemote_identityWhenNotZoomed() {
        val state = AppState()
        val (x, y) = state.displayToRemote(0.25f, 0.75f)
        assertEquals(0.25f, x, 0.0001f)
        assertEquals(0.75f, y, 0.0001f)
    }

    @Test
    fun zoomAt_keepsFocalPointUnderFingers() {
        val state = AppState()
        state.zoomAt(2f, 0.25f, 0.25f)
        assertEquals(2f, state.zoom, 0.0001f)
        val (x, y) = state.displayToRemote(0.25f, 0.25f)
        assertEquals(0.25f, x, 0.0001f)
        assertEquals(0.25f, y, 0.0001f)
        // 放大后左上显示区域对应更靠近中心的远端坐标。
        val (cx, cy) = state.displayToRemote(0.5f, 0.5f)
        assertEquals((0.5f - 0.5f - state.panX) / 2f + 0.5f, cx, 0.0001f)
        assertEquals((0.5f - 0.5f - state.panY) / 2f + 0.5f, cy, 0.0001f)
    }

    @Test
    fun zoomInThenPinchBack_restoresPan() {
        val state = AppState()
        state.zoomAt(3f, 0.8f, 0.2f)
        assertTrue(state.zoom > 2.9f)
        state.zoomAt(0.1f, 0.5f, 0.5f)
        assertEquals(1f, state.zoom, 0.0001f)
        assertEquals(0f, state.panX, 0.0001f)
        assertEquals(0f, state.panY, 0.0001f)
    }

    @Test
    fun panBy_clampsToContentBounds() {
        val state = AppState()
        state.zoomAt(2f, 0.5f, 0.5f)
        state.panBy(5f, -5f)
        assertEquals(0.5f, state.panX, 0.0001f)
        assertEquals(-0.5f, state.panY, 0.0001f)
    }

    @Test
    fun navigate_clearsKeyboard() {
        val state = AppState()
        state.keyboardVisible = true
        state.navigate(MzScreen.Devices)
        assertEquals(MzScreen.Devices, state.screen)
        assertFalse(state.keyboardVisible)
    }

    @Test
    fun handleSystemScroll_ignoredOutsideSession() {
        val state = AppState()
        assertFalse(state.handleSystemScroll(0f, 1f))
        assertFalse(state.handleSystemScroll(1f, 0f))
    }

    @Test
    fun pairingDialog_formatsSixDigitCode() {
        val dialog = PairingDialog("009187", "办公室电脑", "pub-key")
        assertEquals("009 187", dialog.formattedSas)
    }

    @Test
    fun confirmPairing_trust_savesRecordAndShowsToast() {
        val store = InMemoryPairingStore()
        val state = AppState(pairingStoreOverride = store)
        state.pairingDialog = PairingDialog("558196", "办公室电脑", "host-pubkey")
        state.confirmPairing(trust = true)
        assertNull(state.pairingDialog)
        val record = store.find("host-pubkey")
        assertNotNull(record)
        assertEquals("办公室电脑", record?.name)
        assertEquals("558196", record?.lastSas)
        assertEquals(1, state.pairedHosts.size)
        assertEquals("已信任此设备", state.toast?.text)
    }

    @Test
    fun confirmPairing_reject_clearsDialogAndReturnsHome() {
        val store = InMemoryPairingStore()
        val state = AppState(pairingStoreOverride = store)
        state.screen = MzScreen.Connecting
        state.pairingDialog = PairingDialog("558196", "办公室电脑", "host-pubkey")
        state.confirmPairing(trust = false)
        assertNull(state.pairingDialog)
        assertEquals(MzScreen.Home, state.screen)
        assertNull(store.find("host-pubkey"))
        assertEquals("已取消：未信任此设备", state.toast?.text)
    }

    @Test
    fun forgetPairedHost_removesRecordAndUpdatesList() {
        val store = InMemoryPairingStore()
        store.trust(PairedHost("host-pubkey", "办公室电脑", "009187", 1000))
        val state = AppState(pairingStoreOverride = store)
        assertEquals(1, state.pairedHosts.size)
        state.forgetPairedHost("host-pubkey")
        assertNull(store.find("host-pubkey"))
        assertTrue(state.pairedHosts.isEmpty())
        assertEquals("已移除配对记录，下次连接需重新核对 SAS", state.toast?.text)
    }

    @Test
    fun inputMode_defaultsToMouse_andSelectTouchCancelsDragAndShowsToast() {
        val state = AppState()
        assertEquals(InputMode.Mouse, state.inputMode)
        state.dragActive = true
        state.selectInputMode(InputMode.Touch)
        assertEquals(InputMode.Touch, state.inputMode)
        assertFalse(state.dragActive)
        assertTrue(state.toast?.text?.contains("触屏模式") == true)

        state.selectInputMode(InputMode.Mouse)
        assertEquals(InputMode.Mouse, state.inputMode)
        assertTrue(state.toast?.text?.contains("鼠标模式") == true)
    }

    @Test
    fun touchInput_tracksDownMoveUpAndIgnoresEventsOutsideAContact() {
        val state = AppState()
        state.sendTouchMove(0.9f, 0.9f)
        assertEquals(0.5f, state.cursorX, 0.0001f)
        state.sendTouchDown(-1f, 2f)
        assertEquals(0f, state.cursorX, 0.0001f)
        assertEquals(1f, state.cursorY, 0.0001f)
        state.sendTouchMove(0.25f, 0.75f)
        assertEquals(0.25f, state.cursorX, 0.0001f)
        assertEquals(0.75f, state.cursorY, 0.0001f)
        state.sendTouchUp(0.6f, 0.4f)
        assertEquals(0.6f, state.cursorX, 0.0001f)
        assertEquals(0.4f, state.cursorY, 0.0001f)
        // 已抬起后忽略移动，避免重复触点悬空。
        state.sendTouchMove(0.1f, 0.1f)
        assertEquals(0.6f, state.cursorX, 0.0001f)
        assertEquals(0.4f, state.cursorY, 0.0001f)
    }

    @Test
    fun touchpadMove_changesCursorRelativelyAndClampsToScreen() {
        val state = AppState()
        state.moveCursorBy(0.05f, 0f)
        val first = state.cursorX
        assertTrue(first > 0.5f)
        assertEquals(0.5f, state.cursorY, 0.0001f)
        state.moveCursorBy(0.05f, 0f)
        assertTrue(state.cursorX > first)
        state.moveCursorBy(50f, 50f)
        assertEquals(1f, state.cursorX, 0.0001f)
        assertEquals(1f, state.cursorY, 0.0001f)
        state.moveCursorBy(-99f, -99f)
        assertEquals(0f, state.cursorX, 0.0001f)
        assertEquals(0f, state.cursorY, 0.0001f)
    }

    @Test
    fun touchpadDrag_pressesAtCurrentCursorWithoutJumpingAndReleases() {
        val state = AppState()
        state.moveCursorBy(0.1f, 0.1f)
        val x = state.cursorX
        val y = state.cursorY
        state.beginDragAtCursor()
        assertTrue(state.dragActive)
        assertEquals(x, state.cursorX, 0.0001f)
        assertEquals(y, state.cursorY, 0.0001f)
        state.moveCursorBy(0.02f, 0f)
        assertTrue(state.cursorX > x)
        state.endDrag()
        assertFalse(state.dragActive)
    }

    @Test
    fun watchOnly_gatesPointerMovementAndCanBeReleased() {
        val state = AppState()
        state.updateWatchOnly(true)
        assertTrue(state.watchOnly)
        state.sendMouseMove(0.9f, 0.8f)
        assertEquals(0.5f, state.cursorX, 0.0001f)
        assertEquals(0.5f, state.cursorY, 0.0001f)
        state.moveCursorBy(0.2f, 0.2f)
        assertEquals(0.5f, state.cursorX, 0.0001f)
        assertEquals(0.5f, state.cursorY, 0.0001f)
        state.sendTouchDown(0.9f, 0.9f)
        state.sendTouchUp(0.9f, 0.9f)
        assertEquals(0.5f, state.cursorX, 0.0001f)
        state.updateWatchOnly(false)
        assertFalse(state.watchOnly)
        state.sendMouseMove(0.9f, 0.8f)
        assertEquals(0.9f, state.cursorX, 0.0001f)
        assertEquals(0.8f, state.cursorY, 0.0001f)
    }

    @Test
    fun terminal_cannotOpenWhileWatchingOnly() {
        val state = AppState()
        state.updateWatchOnly(true)
        state.openTerminal()
        assertFalse(state.terminalVisible)
        assertTrue(state.toast?.text?.contains("仅观看") == true)
    }

    @Test
    fun touchpadSensitivity_scalesCursorAndScroll() {
        val normal = AppState()
        normal.moveCursorBy(0.05f, 0f)
        val fast = AppState().apply { cursorSensitivity = 2f }
        fast.moveCursorBy(0.05f, 0f)
        assertTrue(fast.cursorX > normal.cursorX)
        val slow = AppState().apply { cursorSensitivity = 0.5f }
        slow.moveCursorBy(0.05f, 0f)
        assertTrue(slow.cursorX < normal.cursorX)

        val scroll = AppState().apply { scrollSensitivity = 1.5f }
        assertEquals(15f, scroll.scrollStepPx(10f), 0.0001f)
    }

    @Test
    fun monitorSelection_closesPanel() {
        val state = AppState()
        state.monitors = listOf(RemoteMonitor(0, "DISPLAY1", 1920, 1080, true))
        state.monitorPanelVisible = true
        state.selectMonitor(0)
        assertFalse(state.monitorPanelVisible)
    }

    @Test
    fun audioMute_togglesWhenTrackIsAvailable() {
        val state = AppState()
        state.audioAvailable = true
        state.toggleAudioMute()
        assertTrue(state.audioMuted)
        state.toggleAudioMute()
        assertFalse(state.audioMuted)
    }

    @Test
    fun terminalHistory_recallsUpAndDown() {
        val state = AppState()
        state.terminalHistory = listOf("echo one", "echo two")
        state.recallTerminalHistory(-1)
        assertEquals("echo two", state.terminalInput)
        state.recallTerminalHistory(-1)
        assertEquals("echo one", state.terminalInput)
        state.recallTerminalHistory(1)
        assertEquals("echo two", state.terminalInput)
    }
}
