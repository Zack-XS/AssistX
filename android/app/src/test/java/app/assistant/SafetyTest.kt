package app.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The app's security rules, checked without a phone. */
class SafetyTest {
    @Test
    fun webLinksNeedAHostAndMayNotCarryUserInfo() {
        assertEquals("https://example.com/path", Safety.webUrl("https://example.com/path"))
        assertEquals("http://192.168.1.20:8790/", Safety.webUrl("http://192.168.1.20:8790/"))
        assertNull(Safety.webUrl("file:///data/data/app.assistant/files/x"))
        assertNull(Safety.webUrl("content://media/external/images/1"))
        assertNull(Safety.webUrl("app.assistant://spotify?code=x"))
        assertNull(Safety.webUrl("https://user:pass@example.com/"))
        assertNull(Safety.webUrl("https://"))
        assertNull(Safety.webUrl(""))
    }

    @Test
    fun oauthUsesHttpsOnly() {
        assertEquals("https://accounts.google.com/o/oauth2/auth", Safety.signInUrl("https://accounts.google.com/o/oauth2/auth"))
        assertNull(Safety.signInUrl("http://192.168.1.20/oauth"))
        assertNull(Safety.signInUrl("https://user@example.com/"))
        assertNull(Safety.signInUrl("javascript:alert(1)"))
    }

    @Test
    fun chatIdsAreShortAndPlain() {
        assertEquals("thr_abc123", Safety.chatId("thr_abc123"))
        assertEquals("system:task:job:1", Safety.chatId("system:task:job:1"))
        assertNull(Safety.chatId("thr_x<script>"))
        assertNull(Safety.chatId("thr_x extra"))
        assertNull(Safety.chatId(""))
        assertNull(Safety.chatId("a".repeat(81)))
        assertNull(Safety.chatId("thr_" + "a".repeat(77)))
    }

    @Test
    fun phoneActionIdsArePlain() {
        assertEquals("pact_01HZX9", Safety.actionId("pact_01HZX9"))
        assertNull(Safety.actionId("pact_1/../../v1/tokens"))
        assertNull(Safety.actionId("pact 1"))
        assertNull(Safety.actionId(""))
        assertNull(Safety.actionId("p".repeat(81)))
    }

    @Test
    fun noticeTextIsCapped() {
        assertEquals("abcde", Safety.text("abcdefgh", 5))
        assertEquals("short", Safety.text("short", 2000))
    }

    @Test
    fun everyInlineScriptIsHashedAndRemoteOnesAreNot() {
        val page = "<head><script id=\"theme-boot\">var a=1</script><script src=\"https://x/y.js\"></script></head><body><script>var b=2</script></body>"
        val h = Safety.scriptHashes(page)
        assertEquals(2, h.size)
        assertEquals(true, h.all { it.startsWith("'sha256-") && it.endsWith("'") })
        assertEquals(false, h[0] == h[1])
        assertEquals(emptyList<String>(), Safety.scriptHashes("<p>none</p>"))
    }
}
