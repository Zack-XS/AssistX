package app.assistant

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.Inet4Address
import java.net.InetAddress
import java.net.URL
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Looks for AssistX servers the user can reach, on two paths. Which rules apply is in [ScanPlan] (unit tested).
 *
 * - **Wi-Fi or Ethernet:** every address of the /24 around the phone, port 8790, `GET /v1/health`. Short timeouts.
 * - **Tailscale:** only when a VPN network with a Tailscale (100.64/10) address is up. That range is far too big to sweep, so
 *   it tries a short list: servers connected to before, and common names under the tailnet's own MagicDNS domain.
 *   Longer timeouts, because the first packets may go through a relay (DERP).
 *
 * A server counts only if its answer says `"name": "AssistX"` (the handshake). Plain http goes only to private ranges.
 * One scan is one-shot (no timers): at most [ScanPlan.MAX_THREADS] probes at once, at most [ScanPlan.BUDGET_MS] in
 * total. [cancel] stops it when the user leaves the screen.
 */
object LanScan {
    const val PORT = ScanPlan.PORT
    private const val PREFS = "app"
    private const val SEEN = "seen" // servers connected to before, one origin per line, newest first

    @Volatile private var current: Run? = null

    /**
     * Calls [found] (from a worker thread) for each server, then [done] exactly once, unless the scan is replaced by a
     * newer one. A scan already running is replaced: the page asking again wants a fresh answer.
     */
    fun start(ctx: Context, found: (JSONObject) -> Unit, done: () -> Unit) {
        val run = Run(ctx.applicationContext, found, done)
        synchronized(this) {
            current?.stop(callDone = false)
            current = run
        }
        Thread(run::execute, "lan-scan").apply { isDaemon = true }.start()
    }

    /** The user left the screen: stop probing now. [report] false stays silent (the page is going away). */
    fun cancel(report: Boolean = true) {
        synchronized(this) {
            current?.stop(callDone = report)
            current = null
        }
    }

    /** The app just connected to [base]: keep it for the next scan (only the origin, newest first, a few). */
    fun remember(ctx: Context, base: String) {
        val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val list = ScanPlan.remember(p.getString(SEEN, "").orEmpty().lines().filter { it.isNotBlank() }, base)
        p.edit().putString(SEEN, list.joinToString("\n")).apply()
    }

    private fun remembered(ctx: Context): List<String> {
        val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val now = p.getString("base", null) ?: BuildConfig.DEFAULT_SERVER
        return listOf(now) + p.getString(SEEN, "").orEmpty().lines().filter { it.isNotBlank() }
    }

    /** What the phone is connected to right now. */
    private class Nets(val wifiIp: String?, val tailscaleIp: String?, val domains: List<String>)

    /**
     * Looks at every network, not only the active one: with Tailscale on, the active network is the VPN, and Wi-Fi is
     * only underneath it. (`allNetworks` is deprecated in API 31 but still answers; a callback would need a service.)
     */
    @Suppress("DEPRECATION")
    private fun networks(ctx: Context): Nets {
        val cm = ctx.getSystemService(ConnectivityManager::class.java) ?: return Nets(null, null, emptyList())
        var wifi: String? = null
        var ts: String? = null
        var domains = emptyList<String>()
        for (net in cm.allNetworks) {
            val caps = cm.getNetworkCapabilities(net) ?: continue
            val lp = cm.getLinkProperties(net) ?: continue
            val v4 = lp.linkAddresses.map { it.address }.filterIsInstance<Inet4Address>()
            if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) {
                val ip = v4.mapNotNull { it.hostAddress }.firstOrNull { ScanPlan.isTailscaleIp(it) } ?: continue
                ts = ip
                domains = ScanPlan.tailnetDomains(lp.domains)
            } else if (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) {
                wifi = v4.firstOrNull { it.isSiteLocalAddress }?.hostAddress ?: wifi
            }
        }
        return Nets(wifi, ts, domains)
    }

    private class Run(val ctx: Context, val found: (JSONObject) -> Unit, val done: () -> Unit) {
        private val cancelled = AtomicBoolean(false)
        private val finished = AtomicBoolean(false)
        private val open = ConcurrentHashMap.newKeySet<HttpURLConnection>()
        private val seen = ConcurrentHashMap.newKeySet<String>()
        @Volatile private var pool: ThreadPoolExecutor? = null

        fun execute() {
            try {
                val nets = networks(ctx)
                val jobs = ArrayList<Pair<String, String>>() // origin to via; Tailscale first, it is the slow one
                if (nets.tailscaleIp != null) ScanPlan.tailscaleCandidates(nets.domains, remembered(ctx), nets.tailscaleIp).forEach { jobs += it to ScanPlan.VIA_TAILSCALE }
                if (nets.wifiIp != null) ScanPlan.wifiHosts(nets.wifiIp).forEach { jobs += "http://$it:$PORT" to ScanPlan.VIA_WIFI }
                if (jobs.isEmpty() || cancelled.get()) return
                val p = Executors.newFixedThreadPool(minOf(ScanPlan.MAX_THREADS, jobs.size)) { r -> Thread(r, "lan-probe").apply { isDaemon = true } } as ThreadPoolExecutor
                pool = p
                if (cancelled.get()) p.shutdownNow()
                try {
                    for ((origin, via) in jobs) p.execute { probe(origin, via)?.let { emit(it) } }
                } catch (e: java.util.concurrent.RejectedExecutionException) {
                    return // cancelled while queueing
                }
                p.shutdown()
                p.awaitTermination(ScanPlan.BUDGET_MS, TimeUnit.MILLISECONDS)
            } catch (e: Exception) {
                // A scan must never crash the app: whatever was found stays, the page gets its `done`.
            } finally {
                stop(callDone = true)
            }
        }

        /** Stops probing; says `done` once if [callDone]. Safe to call from any thread, any number of times. */
        fun stop(callDone: Boolean) {
            cancelled.set(true)
            pool?.shutdownNow()
            open.forEach { try { it.disconnect() } catch (e: Exception) { } }
            if (finished.compareAndSet(false, true) && callDone) done()
        }

        private fun emit(f: ScanPlan.Found) {
            if (cancelled.get() || !seen.add(f.base)) return
            found(JSONObject().put("base", f.base).put("host", f.host).put("name", f.name).put("via", f.via).put("version", f.version).put("setup", f.setup))
        }

        private fun resolve(host: String): List<ByteArray>? = try {
            InetAddress.getAllByName(host).map { it.address }
        } catch (e: Exception) { null }

        private fun probe(origin: String, via: String): ScanPlan.Found? {
            if (cancelled.get()) return null
            val host = ScanPlan.hostOf(origin) ?: return null
            if (origin.startsWith("http://")) {
                val resolved = if (ScanPlan.ipv4(host) != null) emptyList() else resolve(host) ?: return null
                if (!ScanPlan.plainHttpAllowed(host, resolved)) return null
            }
            if (cancelled.get()) return null
            return try {
                val c = URL("$origin/v1/health").openConnection() as HttpURLConnection
                open += c
                try {
                    c.connectTimeout = ScanPlan.connectTimeoutMs(via)
                    c.readTimeout = ScanPlan.readTimeoutMs(via)
                    c.instanceFollowRedirects = false
                    c.useCaches = false
                    if (c.responseCode != 200) null
                    else ScanPlan.accept(c.inputStream.use { readCapped(it) }, origin, via)
                } finally {
                    open -= c
                    c.disconnect()
                }
            } catch (e: Exception) { null }
        }

        /** At most MAX_BODY + 1 bytes, so an oversized answer is seen as too big and then refused. */
        private fun readCapped(input: java.io.InputStream): String {
            val buf = java.io.ByteArrayOutputStream()
            val chunk = ByteArray(1024)
            while (buf.size() <= ScanPlan.MAX_BODY) {
                val n = input.read(chunk)
                if (n < 0) break
                buf.write(chunk, 0, n)
            }
            return buf.toString(Charsets.UTF_8.name())
        }
    }
}
