package com.maozhua.remote.net

import org.junit.Assert.assertEquals
import org.junit.Test

class ConnectionReasonTest {
    @Test
    fun translateConnectionFailureReason_mapsT63SecurityReasons() {
        assertEquals("临时密码错误", translateConnectionFailureReason("bad_password"))
        assertEquals("临时密码已过期", translateConnectionFailureReason("password_expired"))
        assertEquals("主机拒绝了连接", translateConnectionFailureReason("user_rejected"))
        assertEquals("主机正忙", translateConnectionFailureReason("busy"))
        assertEquals("尝试过于频繁，请稍后再试", translateConnectionFailureReason("rate_limited"))
        assertEquals("主机不在线", translateConnectionFailureReason("peer_offline"))
        assertEquals("主机身份验签失败", translateConnectionFailureReason("fingerprint_verify_failed"))
    }

    @Test
    fun translateConnectionFailureReason_passesThroughUnknownAndBlank() {
        assertEquals("some_new_reason", translateConnectionFailureReason("some_new_reason"))
        assertEquals("未知原因", translateConnectionFailureReason(""))
    }
}
