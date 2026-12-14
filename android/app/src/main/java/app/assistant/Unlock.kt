package app.assistant

import android.content.Context
import android.util.Log
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/**
 * "Remember this phone" (docs/15). When you sign in, the server gives this phone a random device key, once. It is
 * kept here sealed by the Android keystore, like the account token, and never stored on the server. If the server
 * restarts it forgets every account's key; any request then answers 423. This phone sends the device key, the
 * account unlocks by itself, and the request is tried again, so nobody types a passphrase. Signing out forgets it.
 */
object Unlock {
    private const val KEY = "device"
    private val lock = Any()
    @Volatile private var lastTry = 0L
    @Volatile private var lastOk = false

    private fun prefs(ctx: Context) = ctx.getSharedPreferences("app", Context.MODE_PRIVATE)

    /** Kept under the strict key when the phone has a screen lock (security review #15), else the plain one. */
    fun save(ctx: Context, deviceJson: String) {
        prefs(ctx).edit().putString(KEY, Vault.sealStrict(deviceJson) ?: Vault.seal(deviceJson)).apply()
    }

    private fun creds(ctx: Context): JSONObject? = try {
        val sealed = prefs(ctx).getString(KEY, null)
        val s = Vault.open(sealed)
        if (s.isNotEmpty() && !Vault.isStrict(sealed)) {
            // Saved by an older version under the plain key: move it to the strict one when that works.
            Vault.sealStrict(s)?.let { prefs(ctx).edit().putString(KEY, it).apply() }
        }
        if (s.isEmpty()) {
            if (Vault.isStrict(sealed)) Log.i("Unlock", "the phone was not unlocked lately; the account unlocks after the next phone unlock")
            null
        } else JSONObject(s)
    } catch (e: Exception) { null }

    private fun post(ctx: Context, path: String, c: JSONObject): Int = try {
        val u = URL(Alarms.base(ctx) + path).openConnection() as HttpURLConnection
        u.requestMethod = "POST"
        u.connectTimeout = 8000
        u.readTimeout = 15000
        u.doOutput = true
        u.setRequestProperty("Content-Type", "application/json")
        u.outputStream.use { it.write(JSONObject().put("device_id", c.optString("id")).put("key", c.optString("key")).toString().toByteArray()) }
        val code = u.responseCode
        u.disconnect()
        code
    } catch (e: Exception) { -1 }

    /** A remembered key is kept on this phone (it may still need a recent phone unlock to open). */
    fun has(ctx: Context): Boolean = !prefs(ctx).getString(KEY, null).isNullOrEmpty()

    /**
     * Unlock this phone's account on the server. True when it is unlocked now. Calls close together share one answer;
     * [force] skips that 4 second share (right after the user confirmed it is them on the lock screen).
     */
    fun ensure(ctx: Context, force: Boolean = false): Boolean = synchronized(lock) {
        if (!force && System.currentTimeMillis() - lastTry < 4000) return lastOk
        val c = creds(ctx)
        if (c == null) { if (force) Log.w("Unlock", "the remembered key did not open after the lock screen check"); return false }
        lastTry = System.currentTimeMillis()
        val code = post(ctx, "/v1/server/unlock", c)
        lastOk = code == 200
        if (!lastOk) Log.w("Unlock", "unlock answered $code")
        lastOk
    }

    /** Sign out for good: the server forgets this phone's key, and so does the phone. */
    fun forget(ctx: Context) {
        creds(ctx)?.let { post(ctx, "/v1/server/unlock/forget", it) }
        prefs(ctx).edit().remove(KEY).apply()
    }
}
