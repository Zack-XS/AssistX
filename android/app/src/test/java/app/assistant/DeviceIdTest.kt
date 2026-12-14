package app.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The install id: stable for one phone and app, never the raw ANDROID_ID, and always 32 lowercase hex. */
class DeviceIdTest {
    @Test
    fun theIdIsTheFirst32HexOfTheSha256() {
        val want = java.security.MessageDigest.getInstance("SHA-256")
            .digest("assistx-device-uid:v1:abcdef0123456789:app.assistant".toByteArray())
            .joinToString("") { "%02x".format(it) }.take(32)
        assertEquals(want, DeviceIdMath.fromAndroidId("abcdef0123456789", "app.assistant"))
    }

    @Test
    fun theSamePhoneGivesTheSameIdAndOthersDiffer() {
        val a = DeviceIdMath.fromAndroidId("abcdef0123456789", "app.assistant")
        assertEquals(a, DeviceIdMath.fromAndroidId("abcdef0123456789", "app.assistant"))
        assertNotEquals(a, DeviceIdMath.fromAndroidId("abcdef0123456780", "app.assistant"))
        assertNotEquals(a, DeviceIdMath.fromAndroidId("abcdef0123456789", "app.other"))
        assertFalse(a.contains("abcdef0123456789"))
        assertTrue(DeviceIdMath.valid(a))
    }

    @Test
    fun missingBlankOrTheKnownBadAndroidIdIsNotUsed() {
        assertFalse(DeviceIdMath.usable(null))
        assertFalse(DeviceIdMath.usable(""))
        assertFalse(DeviceIdMath.usable("   "))
        assertFalse(DeviceIdMath.usable("9774d56d682e549c"))
        assertFalse(DeviceIdMath.usable("9774D56D682E549C"))
        assertTrue(DeviceIdMath.usable("abcdef0123456789"))
    }

    @Test
    fun randomBytesBecome32LowercaseHex() {
        val b = ByteArray(16) { (it * 17 - 128).toByte() }
        val id = DeviceIdMath.fromBytes(b)
        assertEquals(32, id.length)
        assertTrue(DeviceIdMath.valid(id))
        assertEquals("80", id.take(2))
        assertEquals("00ff", DeviceIdMath.hex(byteArrayOf(0, -1)))
    }

    @Test
    fun onlyPlainIdsAreValid() {
        assertTrue(DeviceIdMath.valid("0123456789abcdef0123456789abcdef"))
        assertFalse(DeviceIdMath.valid("0123456789ABCDEF0123456789ABCDEF"))
        assertFalse(DeviceIdMath.valid("0123456789abcdef"))
        assertFalse(DeviceIdMath.valid("0123456789abcdef0123456789abcdeg"))
        assertFalse(DeviceIdMath.valid("0123456789abcdef0123456789abcdef0"))
        assertFalse(DeviceIdMath.valid(""))
    }
}
