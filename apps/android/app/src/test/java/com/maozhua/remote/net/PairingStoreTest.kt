package com.maozhua.remote.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class PairingStoreTest {
    @Test
    fun encodeDecode_roundTripsUnicodeAndSpecialCharacters() {
        val host = PairedHost(
            pubkey = "mbNnYN8DWkYqBlFWGDE2iXMq7hqSfHcuWcJhYlu9cB4=",
            name = "办公室 | 主机.测试",
            lastSas = "009187",
            pairedAt = 1_798_000_000_000L,
        )
        val encoded = encodePairedHost(host)
        assertEquals(host, decodePairedHost(host.pubkey, encoded))
    }

    @Test
    fun decode_rejectsMalformedOrInvalidRecords() {
        val pubkey = "mbNnYN8DWkYqBlFWGDE2iXMq7hqSfHcuWcJhYlu9cB4="
        assertNull(decodePairedHost(pubkey, ""))
        assertNull(decodePairedHost(pubkey, "not-base64.abc.123"))
        assertNull(decodePairedHost(pubkey, encodePairedHost(PairedHost(pubkey, "x", "123456", 1)).dropLast(1)))
        val badSas = PairedHost(pubkey, "x", "abcdef", 1)
        assertNull(decodePairedHost(pubkey, encodePairedHost(badSas)))
    }

    @Test
    fun inMemoryStore_supportsTrustFindForgetAndList() {
        val store = InMemoryPairingStore()
        val a = PairedHost("pub-a", "主机 A", "111111", 100)
        val b = PairedHost("pub-b", "主机 B", "222222", 200)
        store.trust(a)
        store.trust(b)
        assertEquals(a, store.find("pub-a"))
        assertEquals(listOf(b, a), store.list())
        store.forget("pub-a")
        assertNull(store.find("pub-a"))
        assertNotNull(store.find("pub-b"))
        assertEquals(1, store.list().size)
    }
}
