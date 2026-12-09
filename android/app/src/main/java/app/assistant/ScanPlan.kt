package app.assistant

/**
 * The pure rules behind [LanScan]: which addresses are private, which hosts to try, which timeout fits, and which
 * answer counts as an AssistX server. No Android classes and no org.json, so every rule runs in a plain JVM test.
 *
 * Why Tailscale needs its own plan: a tailnet lives in the 100.64/10 range (about four million addresses), far too big to
 * sweep. The app has no Tailscale API key and no Tailscale app exposes its peer list to other apps, so it tries a short
 * list of hosts it can know about: the servers the user connected to before, and a few common names under the
 * tailnet's own MagicDNS domain (`<name>.ts.net`, taken from the VPN network's search domains).
 */
object ScanPlan {
    const val PORT = 8790
    const val VIA_WIFI = "wifi"
    const val VIA_TAILSCALE = "tailscale"

    /** Whole scan, start to `done`. A scan never runs longer than this, whatever the network does. */
    const val BUDGET_MS = 20_000L
    /** Probes in flight at once, both paths together. */
    const val MAX_THREADS = 24
    /** Remembered servers kept for the next scan. */
    const val MAX_REMEMBERED = 8
    const val MAX_BODY = 4096
    const val SERVER_NAME = "AssistX"

    /** Home network: answers in a few ms or not at all. */
    private const val WIFI_CONNECT_MS = 600
    private const val WIFI_READ_MS = 1500
    /** Tailscale: the first packets may go through a relay (DERP) while a direct path is negotiated, often 1 to 3 s. */
    private const val TAILSCALE_CONNECT_MS = 4000
    private const val TAILSCALE_READ_MS = 4000

    fun connectTimeoutMs(via: String): Int = if (via == VIA_TAILSCALE) TAILSCALE_CONNECT_MS else WIFI_CONNECT_MS
    fun readTimeoutMs(via: String): Int = if (via == VIA_TAILSCALE) TAILSCALE_READ_MS else WIFI_READ_MS

    /** Generic names a home server often has. Not anyone's real name; they only matter if the tailnet has such a machine. */
    val COMMON_LABELS = listOf("assistx", "assistant", "server", "homeserver", "home", "nas", "pi", "raspberrypi", "ubuntu", "debian", "mac", "macmini")

    // ---------- addresses ----------

    /** "a.b.c.d" -> its 32 bits (as a Long, so no sign trouble). Null for anything that is not four plain numbers 0-255. */
    fun ipv4(text: String): Long? {
        val parts = text.split('.')
        if (parts.size != 4) return null
        var out = 0L
        for (p in parts) {
            if (p.isEmpty() || p.length > 3 || !p.all { it in '0'..'9' }) return null
            val n = p.toInt()
            if (n > 255) return null
            out = (out shl 8) or n.toLong()
        }
        return out
    }

    /** Is [ip] inside `base/bits`? Both are dotted IPv4 text. */
    fun inCidr(ip: String, base: String, bits: Int): Boolean {
        val b = ipv4(base) ?: return false
        return inCidr(ip, b, bits)
    }

    /** Same, with the base as 32 bits. */
    fun inCidr(ip: String, base: Long, bits: Int): Boolean {
        val a = ipv4(ip) ?: return false
        if (bits !in 0..32) return false
        val mask = if (bits == 0) 0L else (0xFFFFFFFFL shl (32 - bits)) and 0xFFFFFFFFL
        return (a and mask) == (base and mask)
    }

    /** Tailscale's range: 100.64 up to 100.127 (a /10). The base is written as numbers, not as an address. */
    private const val TAILSCALE_BASE = (100L shl 24) or (64L shl 16)

    fun isTailscaleIp(ip: String): Boolean = inCidr(ip, TAILSCALE_BASE, 10)

    /** Home LAN (10/8, 172.16/12, 192.168/16) or link-local 169.254/16. */
    fun isLanIp(ip: String): Boolean =
        inCidr(ip, "10.0.0.0", 8) || inCidr(ip, "172.16.0.0", 12) || inCidr(ip, "192.168.0.0", 16) || inCidr(ip, "169.254.0.0", 16)

    /** Every address plain http may be sent to: home LAN, Tailscale, link-local. Nothing public, nothing loopback. */
    fun isPrivateIp(ip: String): Boolean = isLanIp(ip) || isTailscaleIp(ip)

    /** "192.168.1.23" -> 192.168.1.1 to .254 without the phone itself. Empty if [phoneIp] is not an IPv4 address. */
    fun wifiHosts(phoneIp: String): List<String> {
        if (ipv4(phoneIp) == null) return emptyList()
        val prefix = phoneIp.substringBeforeLast('.')
        return (1..254).map { "$prefix.$it" }.filter { it != phoneIp }
    }

    // ---------- names ----------

    private val LABEL = Regex("^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$")

    /** A plain host name: letters, digits, hyphens and dots only, each part a valid label, at most 253 characters. */
    fun isHostName(host: String): Boolean {
        val h = host.lowercase()
        return h.length in 1..253 && h.split('.').all { LABEL.matches(it) }
    }

    /** MagicDNS and mDNS names: the only names plain http may be tried on (and only if they then resolve to private addresses). */
    fun isTailnetOrLocalName(host: String): Boolean {
        val h = host.lowercase()
        return isHostName(h) && (h.endsWith(".ts.net") || h.endsWith(".local"))
    }

    /** The part to show: "box" for "box.tail1234.ts.net", the address itself for an IP. */
    fun label(host: String): String = if (ipv4(host) != null) host else host.substringBefore('.')

    /**
     * The tailnet domains in a VPN network's DNS search list (`LinkProperties.domains` is comma separated). Only
     * `*.ts.net` names count: Tailscale's own domain, never a company or public domain. Lower case, no duplicates.
     */
    fun tailnetDomains(raw: String?): List<String> =
        (raw ?: "").split(',', ' ', ';').map { it.trim().trim('.').lowercase() }
            .filter { it.endsWith(".ts.net") && isHostName(it) }.distinct().take(2)

    // ---------- where to look ----------

    /** An address to probe: `http://<address>:8790`, or an `https://name` the user connected to before. */
    fun origin(base: String): String? {
        if (base.length > 300) return null
        val u = try { java.net.URI(base.trim()) } catch (e: Exception) { return null }
        val scheme = u.scheme?.lowercase()
        val host = u.host?.lowercase()
        if (scheme != "http" && scheme != "https") return null
        if (host.isNullOrEmpty() || u.userInfo != null) return null
        if (ipv4(host) == null && !isHostName(host)) return null
        val port = if (u.port == -1) "" else ":${u.port}"
        if (u.port != -1 && u.port !in 1..65535) return null
        return "$scheme://$host$port"
    }

    fun hostOf(origin: String): String? = try { java.net.URI(origin).host?.lowercase() } catch (e: Exception) { null }

    /** One resolved address as raw bytes (4 for IPv4, 16 for IPv6): private if plain http may go there. */
    fun isPrivateAddress(b: ByteArray): Boolean = when (b.size) {
        4 -> isPrivateIp(b.joinToString(".") { (it.toInt() and 0xFF).toString() })
        16 -> {
            val first = b[0].toInt() and 0xFF
            val second = b[1].toInt() and 0xFF
            val mapped = (0..9).all { b[it].toInt() == 0 } && (b[10].toInt() and 0xFF) == 0xFF && (b[11].toInt() and 0xFF) == 0xFF
            when {
                mapped -> isPrivateAddress(b.copyOfRange(12, 16))
                (first and 0xFE) == 0xFC -> true // fc00::/7, unique local (Tailscale's own IPv6 range fd7a:115c:a1e0::/48 is in it)
                first == 0xFE && (second and 0xC0) == 0x80 -> true // fe80::/10, link-local
                else -> false
            }
        }
        else -> false
    }

    /**
     * May the app send plain http to [host]? An IP must be in a private range. A name must be a MagicDNS or `.local`
     * name AND every address it resolved to ([resolved], filled by the caller) must be private, so a name can never
     * turn a plain-http probe toward the internet.
     */
    fun plainHttpAllowed(host: String, resolved: List<ByteArray>): Boolean {
        val h = host.lowercase()
        if (ipv4(h) != null) return isPrivateIp(h)
        return isTailnetOrLocalName(h) && resolved.isNotEmpty() && resolved.all { isPrivateAddress(it) }
    }

    /** Does this host name a Tailscale machine (a 100.64/10 address or a `.ts.net` name)? */
    fun isTailscaleHost(host: String): Boolean {
        val h = host.lowercase()
        return if (ipv4(h) != null) isTailscaleIp(h) else h.endsWith(".ts.net") && isHostName(h)
    }

    /** Puts [base] first in the remembered list: valid origins only, no duplicates, at most [MAX_REMEMBERED]. */
    fun remember(list: List<String>, base: String): List<String> {
        val o = origin(base) ?: return list.take(MAX_REMEMBERED)
        return (listOf(o) + list.filter { it != o }).take(MAX_REMEMBERED)
    }

    /**
     * The hosts to try on a tailnet, most likely first, no duplicates, [ownIp] (this phone) left out:
     * 1. the server the app is set to now, and servers connected to before, if they are Tailscale hosts;
     * 2. common names under each tailnet domain, `http` on [PORT].
     */
    fun tailscaleCandidates(domains: List<String>, remembered: List<String>, ownIp: String?): List<String> {
        val out = LinkedHashSet<String>()
        for (r in remembered.take(MAX_REMEMBERED + 1)) { // the server set now, plus the saved ones
            val o = origin(r) ?: continue
            val h = hostOf(o) ?: continue
            if (h == ownIp || !isTailscaleHost(h)) continue
            out += o
        }
        for (d in domains) for (l in COMMON_LABELS) out += "http://$l.$d:$PORT"
        return out.toList()
    }

    // ---------- the answer ----------

    /** What a server told us, ready for the page. */
    data class Found(val base: String, val host: String, val name: String, val via: String, val version: String, val setup: Boolean)

    /**
     * Accepts a `/v1/health` answer only if it is a JSON object whose `name` is exactly "AssistX". Anything else (a
     * router page, another JSON service, a name with different case, a list) is not a server.
     */
    fun accept(body: String, origin: String, via: String): Found? {
        if (body.length > MAX_BODY) return null
        val j = MiniJson.parseObject(body) ?: return null
        if (j["name"] != SERVER_NAME) return null
        val host = hostOf(origin) ?: return null
        val version = (j["version"] as? String ?: "").filter { it >= ' ' && it != '\u007f' }.take(40)
        return Found(origin, host, label(host), via, version, j["setup"] == true)
    }
}

/**
 * A small strict JSON reader for one short answer. org.json is part of Android but only a stub in JVM tests, so the
 * acceptance rule uses this instead. Objects become maps, arrays lists, numbers Double. Nesting is capped.
 */
object MiniJson {
    private const val MAX_DEPTH = 8

    fun parseObject(text: String): Map<String, Any?>? = try {
        val p = P(text)
        p.ws()
        val v = p.value(0)
        p.ws()
        @Suppress("UNCHECKED_CAST")
        if (p.i == text.length && v is Map<*, *>) v as Map<String, Any?> else null
    } catch (e: IllegalArgumentException) {
        null
    }

    private class P(val s: String) {
        var i = 0
        fun ws() { while (i < s.length && s[i] in " \t\r\n") i++ }
        fun fail(): Nothing = throw IllegalArgumentException()
        fun peek(): Char = if (i < s.length) s[i] else fail()

        fun value(depth: Int): Any? {
            if (depth > MAX_DEPTH) fail()
            ws()
            return when (peek()) {
                '{' -> obj(depth)
                '[' -> arr(depth)
                '"' -> str()
                't' -> lit("true", true)
                'f' -> lit("false", false)
                'n' -> lit("null", null)
                else -> num()
            }
        }

        fun lit(word: String, v: Any?): Any? {
            if (!s.startsWith(word, i)) fail()
            i += word.length
            return v
        }

        fun num(): Double {
            val start = i
            while (i < s.length && s[i] in "+-0123456789.eE") i++
            return s.substring(start, i).toDoubleOrNull() ?: fail()
        }

        fun str(): String {
            if (peek() != '"') fail()
            i++
            val sb = StringBuilder()
            while (true) {
                if (i >= s.length) fail()
                val c = s[i++]
                when {
                    c == '"' -> return sb.toString()
                    c < ' ' -> fail()
                    c == '\\' -> {
                        if (i >= s.length) fail()
                        when (val e = s[i++]) {
                            '"', '\\', '/' -> sb.append(e)
                            'b' -> sb.append('\b')
                            'f' -> sb.append('\u000c')
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'u' -> {
                                if (i + 4 > s.length) fail()
                                sb.append(s.substring(i, i + 4).toIntOrNull(16)?.toChar() ?: fail())
                                i += 4
                            }
                            else -> fail()
                        }
                    }
                    else -> sb.append(c)
                }
            }
        }

        fun arr(depth: Int): List<Any?> {
            i++
            val out = ArrayList<Any?>()
            ws()
            if (peek() == ']') { i++; return out }
            while (true) {
                out += value(depth + 1)
                ws()
                when (peek()) {
                    ',' -> i++
                    ']' -> { i++; return out }
                    else -> fail()
                }
            }
        }

        fun obj(depth: Int): Map<String, Any?> {
            i++
            val out = LinkedHashMap<String, Any?>()
            ws()
            if (peek() == '}') { i++; return out }
            while (true) {
                ws()
                val k = str()
                ws()
                if (peek() != ':') fail()
                i++
                if (out.containsKey(k)) fail() // two "name" keys could hide the real one
                out[k] = value(depth + 1)
                ws()
                when (peek()) {
                    ',' -> i++
                    '}' -> { i++; return out }
                    else -> fail()
                }
            }
        }
    }
}
