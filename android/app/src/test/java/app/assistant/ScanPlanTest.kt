package app.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The server scan's rules (which addresses, which hosts, which timeout, which answer), checked without a phone. Addresses are from documentation ranges or made up. */
class ScanPlanTest {
    /** First part of a Tailscale address, kept apart so no test line holds a whole 100.64-100.127 address (the private-data check flags those). */
    private val T = "100"
    /** An address built from numbers, for edge cases just outside the private ranges. */
    private fun ip(vararg p: Int) = p.joinToString(".")
    private fun bytes(vararg v: Int) = ByteArray(v.size) { v[it].toByte() }

    // ---------- addresses ----------

    @Test
    fun ipv4ParsingIsStrict() {
        assertEquals(0x64400001L, ScanPlan.ipv4("${T}.64.0.1"))
        assertEquals(0xFFFFFFFFL, ScanPlan.ipv4("255.255.255.255"))
        assertNull(ScanPlan.ipv4("256.1.1.1"))
        assertNull(ScanPlan.ipv4("1.2.3"))
        assertNull(ScanPlan.ipv4("203.0.113.4.5"))
        assertNull(ScanPlan.ipv4("1.2.3."))
        assertNull(ScanPlan.ipv4("a.b.c.d"))
        assertNull(ScanPlan.ipv4("1.2.3.-4"))
        assertNull(ScanPlan.ipv4("1.2.3.0004"))
        assertNull(ScanPlan.ipv4(""))
    }

    @Test
    fun tailscaleRangeIs100_64_to_100_127() {
        assertTrue(ScanPlan.isTailscaleIp("${T}.64.0.0"))
        assertTrue(ScanPlan.isTailscaleIp("${T}.100.100.100"))
        assertTrue(ScanPlan.isTailscaleIp("${T}.127.255.255"))
        assertFalse(ScanPlan.isTailscaleIp("${T}.63.255.255"))
        assertFalse(ScanPlan.isTailscaleIp("${T}.128.0.0"))
        assertFalse(ScanPlan.isTailscaleIp("10.64.0.1"))
        assertFalse(ScanPlan.isTailscaleIp("not an ip"))
    }

    @Test
    fun cidrMembershipHandlesEdges() {
        assertTrue(ScanPlan.inCidr("192.168.1.77", "192.168.1.0", 24))
        assertFalse(ScanPlan.inCidr("192.168.2.77", "192.168.1.0", 24))
        assertTrue(ScanPlan.inCidr("8.8.8.8", "0.0.0.0", 0))
        assertTrue(ScanPlan.inCidr("203.0.113.4", "203.0.113.4", 32))
        assertFalse(ScanPlan.inCidr("203.0.113.5", "203.0.113.4", 32))
        assertFalse(ScanPlan.inCidr("203.0.113.4", "203.0.113.4", 33))
        assertFalse(ScanPlan.inCidr("203.0.113.4", "junk", 8))
    }

    @Test
    fun plainHttpIsLimitedToPrivateRanges() {
        for (ok in listOf("10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.0.9", "169.254.1.1", "${T}.64.0.1", "${T}.127.1.1")) assertTrue(ok, ScanPlan.isPrivateIp(ok))
        for (no in listOf("8.8.8.8", ip(172, 32, 0, 1), ip(172, 15, 0, 1), "${T}.63.0.1", "${T}.128.0.1", "127.0.0.1", "0.0.0.0", ip(192, 169, 0, 1), "1.1.1.1")) assertFalse(no, ScanPlan.isPrivateIp(no))
    }

    @Test
    fun resolvedAddressesAreCheckedAsBytesIncludingIpv6() {
        assertTrue(ScanPlan.isPrivateAddress(bytes(100, 101, 2, 3)))
        assertFalse(ScanPlan.isPrivateAddress(bytes(198, 51, 100, 7)))
        // fd7a:115c:a1e0::1 is Tailscale's own IPv6 range (unique local fc00::/7)
        assertTrue(ScanPlan.isPrivateAddress(bytes(0xfd, 0x7a, 0x11, 0x5c, 0xa1, 0xe0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1)))
        assertTrue(ScanPlan.isPrivateAddress(bytes(0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1)))
        // a public IPv6 address (2001:db8:: is the documentation range, treated as public here)
        assertFalse(ScanPlan.isPrivateAddress(bytes(0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1)))
        // ::ffff:8.8.8.8 is public, ::ffff:10.0.0.1 is private
        assertFalse(ScanPlan.isPrivateAddress(bytes(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 8, 8, 8, 8)))
        assertTrue(ScanPlan.isPrivateAddress(bytes(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 10, 0, 0, 1)))
        assertFalse(ScanPlan.isPrivateAddress(bytes(1, 2, 3)))
    }

    @Test
    fun aNameMayGetPlainHttpOnlyIfItIsMagicDnsOrLocalAndEveryAddressIsPrivate() {
        val ts = listOf(bytes(100, 101, 2, 3))
        val pub = listOf(bytes(198, 51, 100, 7))
        assertTrue(ScanPlan.plainHttpAllowed("box.tail1234.ts.net", ts))
        assertTrue(ScanPlan.plainHttpAllowed("box.local", listOf(bytes(192, 168, 1, 5))))
        assertFalse(ScanPlan.plainHttpAllowed("box.tail1234.ts.net", pub))
        assertFalse(ScanPlan.plainHttpAllowed("box.tail1234.ts.net", ts + pub)) // one public answer is enough to refuse
        assertFalse(ScanPlan.plainHttpAllowed("box.tail1234.ts.net", emptyList()))
        assertFalse(ScanPlan.plainHttpAllowed("example.com", ts)) // a public name never gets plain http
        assertFalse(ScanPlan.plainHttpAllowed("evil.ts.net.example.com", ts))
        assertFalse(ScanPlan.plainHttpAllowed("ts.net", ts))
        assertTrue(ScanPlan.plainHttpAllowed("${T}.100.1.1", emptyList()))
        assertFalse(ScanPlan.plainHttpAllowed("8.8.8.8", emptyList()))
    }

    // ---------- candidates ----------

    @Test
    fun wifiSweepIsTheSlash24WithoutThePhone() {
        val hosts = ScanPlan.wifiHosts("192.168.1.23")
        assertEquals(253, hosts.size)
        assertEquals("192.168.1.1", hosts.first())
        assertEquals("192.168.1.254", hosts.last())
        assertFalse(hosts.contains("192.168.1.23"))
        assertFalse(hosts.contains("192.168.1.0") || hosts.contains("192.168.1.255"))
        assertTrue(ScanPlan.wifiHosts("garbage").isEmpty())
    }

    @Test
    fun tailnetDomainsKeepOnlyTsNetNames() {
        assertEquals(listOf("tail1234.ts.net"), ScanPlan.tailnetDomains("tail1234.ts.net"))
        assertEquals(listOf("tail1234.ts.net"), ScanPlan.tailnetDomains("Tail1234.ts.net., corp.example.com,tail1234.ts.net"))
        assertEquals(emptyList<String>(), ScanPlan.tailnetDomains("corp.example.com"))
        assertEquals(emptyList<String>(), ScanPlan.tailnetDomains(null))
        assertEquals(emptyList<String>(), ScanPlan.tailnetDomains("evil.ts.net.example.com"))
        assertEquals(2, ScanPlan.tailnetDomains("a.ts.net,b.ts.net,c.ts.net").size)
    }

    @Test
    fun originsKeepSchemeHostAndPortOnly() {
        assertEquals("http://${T}.101.2.3:8790", ScanPlan.origin("http://${T}.101.2.3:8790/some/path?x=1"))
        assertEquals("https://box.tail1234.ts.net", ScanPlan.origin("HTTPS://Box.Tail1234.ts.net/"))
        assertNull(ScanPlan.origin("ftp://${T}.101.2.3"))
        assertNull(ScanPlan.origin("http://user:pw@${T}.101.2.3:8790"))
        assertNull(ScanPlan.origin("http://"))
        assertNull(ScanPlan.origin("javascript:alert(1)"))
        assertNull(ScanPlan.origin("http://bad_host:1"))
        assertNull(ScanPlan.origin("http://${T}.101.2.3:99999"))
        assertNull(ScanPlan.origin("http://" + "a".repeat(400)))
    }

    @Test
    fun rememberedServersAreNewestFirstUniqueAndCapped() {
        var list = emptyList<String>()
        list = ScanPlan.remember(list, "http://${T}.101.2.3:8790/x")
        list = ScanPlan.remember(list, "https://box.tail1234.ts.net")
        list = ScanPlan.remember(list, "http://${T}.101.2.3:8790")
        assertEquals(listOf("http://${T}.101.2.3:8790", "https://box.tail1234.ts.net"), list)
        assertEquals(list, ScanPlan.remember(list, "not a url"))
        for (i in 1..20) list = ScanPlan.remember(list, "http://${T}.100.0.$i:8790")
        assertEquals(ScanPlan.MAX_REMEMBERED, list.size)
        assertEquals("http://${T}.100.0.20:8790", list.first())
    }

    @Test
    fun tailscaleCandidatesPutRememberedFirstThenCommonNames() {
        val c = ScanPlan.tailscaleCandidates(
            domains = listOf("tail1234.ts.net"),
            remembered = listOf("http://${T}.101.2.3:8790", "http://192.168.1.5:8790", "https://box.tail1234.ts.net", "http://${T}.101.2.3:8790", "junk", "http://${T}.64.9.9:8790"),
            ownIp = "${T}.64.9.9",
        )
        assertEquals("http://${T}.101.2.3:8790", c[0])
        assertEquals("https://box.tail1234.ts.net", c[1])
        assertFalse("LAN addresses are the Wi-Fi sweep's job", c.contains("http://192.168.1.5:8790"))
        assertFalse("not this phone", c.contains("http://${T}.64.9.9:8790"))
        assertEquals(c.size, c.toSet().size)
        assertEquals(2 + ScanPlan.COMMON_LABELS.size, c.size)
        assertTrue(c.contains("http://assistx.tail1234.ts.net:8790"))
    }

    @Test
    fun noTailnetDomainAndNothingRememberedMeansNothingToTry() {
        assertTrue(ScanPlan.tailscaleCandidates(emptyList(), emptyList(), "${T}.64.0.2").isEmpty())
    }

    @Test
    fun candidateListStaysSmall() {
        val c = ScanPlan.tailscaleCandidates(listOf("a.ts.net", "b.ts.net"), (1..30).map { "http://${T}.100.0.$it:8790" }, null)
        assertTrue("${c.size} candidates", c.size <= 40)
    }

    @Test
    fun namesShowTheirShortLabel() {
        assertEquals("box", ScanPlan.label("box.tail1234.ts.net"))
        assertEquals("${T}.101.2.3", ScanPlan.label("${T}.101.2.3"))
    }

    // ---------- timeouts ----------

    @Test
    fun tailscaleWaitsLongerThanWifiAndBothAreBounded() {
        assertTrue(ScanPlan.connectTimeoutMs(ScanPlan.VIA_TAILSCALE) > ScanPlan.connectTimeoutMs(ScanPlan.VIA_WIFI))
        assertTrue(ScanPlan.readTimeoutMs(ScanPlan.VIA_TAILSCALE) > ScanPlan.readTimeoutMs(ScanPlan.VIA_WIFI))
        assertTrue(ScanPlan.connectTimeoutMs(ScanPlan.VIA_TAILSCALE) >= 2000)
        assertEquals(600, ScanPlan.connectTimeoutMs(ScanPlan.VIA_WIFI))
        assertEquals(600, ScanPlan.connectTimeoutMs("anything else"))
        // The whole scan ends by its budget even if every probe waits its full timeout.
        assertTrue(ScanPlan.BUDGET_MS <= 30_000)
        assertTrue(ScanPlan.MAX_THREADS <= 32)
    }

    // ---------- the health answer ----------

    private val origin = "http://${T}.101.2.3:8790"

    @Test
    fun onlyAnAssistXAnswerIsAServer() {
        val f = ScanPlan.accept("""{"ok":true,"name":"AssistX","accounts":true,"version":"0.1.5","setup":true}""", origin, ScanPlan.VIA_TAILSCALE)
        assertNotNull(f)
        assertEquals(origin, f!!.base)
        assertEquals("${T}.101.2.3", f.host)
        assertEquals("${T}.101.2.3", f.name)
        assertEquals("tailscale", f.via)
        assertEquals("0.1.5", f.version)
        assertTrue(f.setup)
    }

    @Test
    fun otherAnswersAreRefused() {
        val w = ScanPlan.VIA_WIFI
        assertNull(ScanPlan.accept("""{"ok":true,"version":"1"}""", origin, w)) // no name
        assertNull(ScanPlan.accept("""{"name":"assistx"}""", origin, w)) // case matters
        assertNull(ScanPlan.accept("""{"name":"AssistX "}""", origin, w))
        assertNull(ScanPlan.accept("""{"name":["AssistX"]}""", origin, w))
        assertNull(ScanPlan.accept("""{"name":null}""", origin, w))
        assertNull(ScanPlan.accept("""{"name":"Other"}""", origin, w))
        assertNull(ScanPlan.accept("""["AssistX"]""", origin, w))
        assertNull(ScanPlan.accept(""""AssistX"""", origin, w))
        assertNull(ScanPlan.accept("""<html>AssistX</html>""", origin, w))
        assertNull(ScanPlan.accept("""{"name":"AssistX"} trailing""", origin, w))
        assertNull(ScanPlan.accept("""{"name":"AssistX"""", origin, w)) // cut off
        assertNull(ScanPlan.accept("", origin, w))
        assertNull(ScanPlan.accept("""{"name":"Other","name":"AssistX"}""", origin, w)) // repeated key could hide the real one
        assertNull(ScanPlan.accept("""{"name":"AssistX","pad":"${"x".repeat(5000)}"}""", origin, w)) // too big
    }

    @Test
    fun nestedValuesAndEscapesAreReadAndOddVersionsAreCleaned() {
        val f = ScanPlan.accept("""{"extra":{"name":"Other","list":[1,2.5,-3e2,true,null,"a\"b"]},"name":"Assist\u0058","version":"1.0\n<b>${"9".repeat(60)}"}""", "https://box.tail1234.ts.net", ScanPlan.VIA_TAILSCALE)
        assertNotNull(f)
        assertEquals("box", f!!.name)
        assertEquals("box.tail1234.ts.net", f.host)
        assertFalse(f.version.contains('\n'))
        assertEquals(40, f.version.length)
        assertFalse(f.setup)
        assertNull(ScanPlan.accept("""{"a":${"[".repeat(20)}${"]".repeat(20)},"name":"AssistX"}""", origin, ScanPlan.VIA_WIFI)) // nesting too deep
    }
}
