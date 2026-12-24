package com.maozhua.remote.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectionReasonTest {
    @Test
    fun translateConnectionFailureReason_mapsCodeReasons() {
        assertEquals("连接码错误", translateConnectionFailureReason("bad_password"))
        assertEquals("临时连接码已过期", translateConnectionFailureReason("password_expired"))
        assertEquals(
            "临时连接码已失效（本次会话结束后不可再用），请使用永久连接码或获取新的临时连接码",
            translateConnectionFailureReason("temporary_code_expired"),
        )
        assertEquals("该地址对应多台电脑，无法仅凭 IP 自动选择", translateConnectionFailureReason("device_id_required"))
        assertEquals("被控电脑拒绝了连接", translateConnectionFailureReason("user_rejected"))
        assertEquals("被控电脑正忙", translateConnectionFailureReason("busy"))
        assertEquals("尝试过于频繁，请稍后再试", translateConnectionFailureReason("rate_limited"))
        assertEquals("被控电脑不在线", translateConnectionFailureReason("peer_offline"))
        assertEquals("主机身份验签失败", translateConnectionFailureReason("fingerprint_verify_failed"))
    }

    @Test
    fun isNonRetryableFailure_stopsReconnectOnCodeErrors() {
        assertTrue(isNonRetryableFailure("连接失败：临时连接码已失效（本次会话结束后不可再用），请使用永久连接码或获取新的临时连接码"))
        assertTrue(isNonRetryableFailure("连接失败：连接码错误"))
        assertFalse(isNonRetryableFailure("连接失败：被控电脑不在线"))
        assertFalse(isNonRetryableFailure("连接断开：心跳超时，连接已断开"))
    }

    @Test
    fun translateConnectionFailureReason_passesThroughUnknownAndBlank() {
        assertEquals("some_new_reason", translateConnectionFailureReason("some_new_reason"))
        assertEquals("未知原因", translateConnectionFailureReason(""))
    }
}
