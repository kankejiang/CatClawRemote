package com.maozhua.remote.state

import com.maozhua.remote.net.InMemoryPairingStore
import com.maozhua.remote.net.PairedHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppStateTest {
    @Test
    fun startConnect_entersConnecting_withResetStep() {
        val state = AppState()
        state.connectingStep = 3
        state.startConnect("Ubuntu 开发机")
        assertEquals(MzScreen.Connecting, state.screen)
        assertEquals("Ubuntu 开发机", state.deviceName)
        assertEquals(0, state.connectingStep)
        assertFalse(state.keyboardVisible)
    }

    @Test
    fun acceptRequest_startsConnecting_andClosesSheet() {
        val state = AppState()
        state.openRequestSheet()
        assertTrue(state.requestSheet)
        state.closeRequestSheet(accepted = true)
        assertFalse(state.requestSheet)
        assertEquals(MzScreen.Connecting, state.screen)
        assertEquals("Windows 工作站", state.deviceName)
    }

    @Test
    fun rejectRequest_keepsHome_andShowsToast() {
        val state = AppState()
        state.requestSheet = true
        state.closeRequestSheet(accepted = false)
        assertFalse(state.requestSheet)
        assertEquals(MzScreen.Home, state.screen)
        assertEquals("已拒绝连接请求", state.toast?.text)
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
        state.startConnect("Windows 工作站")
        state.screen = MzScreen.Session
        state.keyboardVisible = true
        state.toggleMod("Ctrl")
        state.disconnect()
        assertEquals(MzScreen.Home, state.screen)
        assertFalse(state.keyboardVisible)
        assertTrue(state.mods.isEmpty())
        assertEquals("已断开与 Windows 工作站 的连接", state.toast?.text)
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
        state.navigate(MzScreen.Scanner)
        assertEquals(MzScreen.Scanner, state.screen)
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
        val dialog = PairingDialog("009187", "Windows 工作站", "pub-key")
        assertEquals("009 187", dialog.formattedSas)
    }

    @Test
    fun confirmPairing_trust_savesRecordAndShowsToast() {
        val store = InMemoryPairingStore()
        val state = AppState(pairingStoreOverride = store)
        state.pairingDialog = PairingDialog("558196", "Windows 工作站", "host-pubkey")
        state.confirmPairing(trust = true)
        assertNull(state.pairingDialog)
        val record = store.find("host-pubkey")
        assertNotNull(record)
        assertEquals("Windows 工作站", record?.name)
        assertEquals("558196", record?.lastSas)
        assertEquals(1, state.pairedHosts.size)
        assertEquals("已信任此设备", state.toast?.text)
    }

    @Test
    fun confirmPairing_reject_clearsDialogAndReturnsHome() {
        val store = InMemoryPairingStore()
        val state = AppState(pairingStoreOverride = store)
        state.screen = MzScreen.Connecting
        state.pairingDialog = PairingDialog("558196", "Windows 工作站", "host-pubkey")
        state.confirmPairing(trust = false)
        assertNull(state.pairingDialog)
        assertEquals(MzScreen.Home, state.screen)
        assertNull(store.find("host-pubkey"))
        assertEquals("已取消：未信任此设备", state.toast?.text)
    }

    @Test
    fun forgetPairedHost_removesRecordAndUpdatesList() {
        val store = InMemoryPairingStore()
        store.trust(PairedHost("host-pubkey", "Windows 工作站", "009187", 1000))
        val state = AppState(pairingStoreOverride = store)
        assertEquals(1, state.pairedHosts.size)
        state.forgetPairedHost("host-pubkey")
        assertNull(store.find("host-pubkey"))
        assertTrue(state.pairedHosts.isEmpty())
        assertEquals("已移除配对记录，下次连接需重新核对 SAS", state.toast?.text)
    }
}
