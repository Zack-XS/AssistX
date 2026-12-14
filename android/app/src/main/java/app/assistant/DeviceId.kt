package app.assistant

import android.content.Context
import android.provider.Settings
import android.util.Log
import java.security.SecureRandom

/**
 * One id for this app on this phone, the same after signing out and back in, so the server knows it is the same
 * phone and not a new one. It is derived from the phone's ANDROID_ID (already one per app signing key and user),
 * hashed with the package name so the raw ANDROID_ID never leaves the phone. Phones with a missing or known-bad
 * ANDROID_ID get random bytes instead.
 *
 * It lives in its own prefs file (`install`), never in `app`: signing out (`clearConfig`, `forgetDevice`) must not
 * clear it. Backups exclude all prefs (data_extraction_rules.xml), so it never moves to another phone.
 */
object DeviceId {
    private const val TAG = "DeviceId"
    private const val PREFS = "install"
    private const val KEY = "uid"
    @Volatile private var cached: String? = null

    fun get(ctx: Context): String {
        cached?.let { return it }
        synchronized(this) {
            cached?.let { return it }
            val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val kept = p.getString(KEY, null)
            if (kept != null && DeviceIdMath.valid(kept)) { cached = kept; return kept }
            val aid = try { Settings.Secure.getString(ctx.contentResolver, Settings.Secure.ANDROID_ID) } catch (e: Exception) { null }
            val uid = if (DeviceIdMath.usable(aid)) {
                DeviceIdMath.fromAndroidId(aid!!, ctx.packageName)
            } else {
                Log.i(TAG, "no usable ANDROID_ID: using a random install id")
                DeviceIdMath.fromBytes(ByteArray(16).also { SecureRandom().nextBytes(it) })
            }
            p.edit().putString(KEY, uid).commit() // written at once: a second process must read the same id
            Log.i(TAG, "made the install id")
            cached = uid
            return uid
        }
    }
}

/** The pure part of [DeviceId], unit tested on the JVM. */
object DeviceIdMath {
    const val PREFIX = "assistx-device-uid:v1:"
    /** The one ANDROID_ID that a batch of old phones all share: useless as an id. */
    const val BAD_ANDROID_ID = "9774d56d682e549c"
    private val UID = Regex("^[0-9a-f]{32}$")

    fun usable(androidId: String?): Boolean = !androidId.isNullOrBlank() && !androidId.trim().equals(BAD_ANDROID_ID, ignoreCase = true)

    /** The first 32 lowercase hex characters of SHA-256("assistx-device-uid:v1:" + ANDROID_ID + ":" + package). */
    fun fromAndroidId(androidId: String, packageName: String): String {
        val d = java.security.MessageDigest.getInstance("SHA-256").digest((PREFIX + androidId + ":" + packageName).toByteArray(Charsets.UTF_8))
        return hex(d).take(32)
    }

    /** 16 random bytes as 32 lowercase hex characters. */
    fun fromBytes(b: ByteArray): String = hex(b).take(32).padEnd(32, '0')

    fun valid(uid: String): Boolean = UID.matches(uid)

    fun hex(b: ByteArray): String {
        val sb = StringBuilder(b.size * 2)
        for (x in b) { val v = x.toInt() and 0xFF; sb.append("0123456789abcdef"[v shr 4]).append("0123456789abcdef"[v and 0xF]) }
        return sb.toString()
    }
}
