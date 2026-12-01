package app.assistant

/**
 * Small, pure checks shared by the WebView and notifications.
 *
 * Kept out of the Android classes so they can be unit tested without an emulator. The rules are
 * the ones in docs/security/safety-rules.md: only normal web links leave the app, and every id that
 * comes back from the server is checked before it is put in an Intent.
 *
 * java.net.URI is used on purpose: it is the same on the phone and in a plain JVM test.
 */
object Safety {
    private val CHAT_ID = Regex("^[A-Za-z0-9_:.-]{1,80}$")
    private const val MAX_URL = 4096

    /** A link that may open in the browser: http(s), a real host, and no user info. */
    fun webUrl(raw: String): String? {
        if (raw.length > MAX_URL) return null
        return try {
            val u = java.net.URI(raw)
            if ((u.scheme == "https" || u.scheme == "http") && !u.host.isNullOrBlank() && u.userInfo == null) u.toString() else null
        } catch (e: Exception) {
            null
        }
    }

    /** The OAuth sign-in page is stricter: https only. */
    fun signInUrl(raw: String): String? {
        if (raw.length > MAX_URL) return null
        return try {
            val u = java.net.URI(raw)
            if (u.scheme == "https" && !u.host.isNullOrBlank() && u.userInfo == null) u.toString() else null
        } catch (e: Exception) {
            null
        }
    }

    /** Chat ids are short and plain, so they can never carry script or extra Intent data. */
    fun chatId(raw: String): String? = raw.takeIf { CHAT_ID.matches(it) }

    /** Notification text is capped before it reaches Android. */
    fun text(raw: String, max: Int): String = raw.take(max)
}