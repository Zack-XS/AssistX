package app.assistant

import androidx.activity.ComponentActivity
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * Optional Google Home connector. Google's Home APIs SDK is an open-beta Android SDK that the
 * owner downloads into Maven Local. Normal builds contain this stable bridge and report that the
 * SDK is unavailable; `-PgoogleHomeSdk=true` also compiles GoogleHomeSdkConnector.kt.
 *
 * The server never receives Google credentials. It gets only checked device metadata and sends
 * exact device actions back through the existing phone action queue.
 */
interface GoogleHomeBackend {
    fun attach(activity: ComponentActivity)
    fun state(): JSONObject
    fun requestPermission(done: (JSONObject) -> Unit)
    fun devices(): JSONArray
    fun control(args: JSONObject): JSONObject
}

object GoogleHome {
    private val io = Executors.newSingleThreadExecutor()
    @Volatile private var backend: GoogleHomeBackend? = null
    @Volatile private var lastError = ""
    @Volatile private var lastCount = 0

    fun attach(activity: ComponentActivity) {
        backend = try {
            val c = Class.forName("app.assistant.googlehome.GoogleHomeSdkConnector")
            (c.getDeclaredConstructor().newInstance() as GoogleHomeBackend).also { it.attach(activity) }
        } catch (e: Exception) {
            lastError = "Google Home SDK is not installed in this build."
            null
        }
    }

    fun state(): JSONObject {
        val own = backend?.state() ?: JSONObject().put("sdk", false).put("connected", false)
        own.put("devices", lastCount)
        if (lastError.isNotBlank()) own.put("error", lastError)
        return own
    }

    fun connect(activity: ComponentActivity, done: (JSONObject) -> Unit) {
        val b = backend ?: return done(state())
        activity.runOnUiThread {
            b.requestPermission { r ->
                if (!r.optBoolean("connected")) lastError = r.optString("error")
                else lastError = ""
                if (r.optBoolean("connected")) syncServer(activity) { done(state()) }
                else {
                    io.execute {
                        Alarms.http(activity, "POST", "/v1/google-home/devices", JSONObject().put("devices", JSONArray()).toString())
                        lastCount = 0
                        done(state())
                    }
                }
            }
        }
    }

    fun syncServer(ctx: android.content.Context, done: ((JSONObject) -> Unit)? = null) {
        val b = backend ?: return done?.invoke(state()) ?: Unit
        io.execute {
            val out = try {
                val devices = b.devices()
                lastCount = devices.length()
                val body = JSONObject().put("devices", devices)
                val (code, text) = Alarms.http(ctx, "POST", "/v1/google-home/devices", body.toString())
                if (code == 200) { lastError = ""; state() }
                else state().put("error", try { JSONObject(text).optJSONObject("error")?.optString("message") ?: "Server answered $code" } catch (_: Exception) { "Server answered $code" })
            } catch (e: Exception) {
                lastError = e.message ?: "Google Home sync failed"
                state()
            }
            done?.invoke(out)
        }
    }

    /** Called by PhoneActions on its worker. */
    fun run(tool: String, args: JSONObject): JSONObject {
        val b = backend ?: return JSONObject().put("ok", false).put("error", "Google Home SDK is not installed in this app build.")
        return try {
            when (tool) {
                "google_home_sync" -> {
                    val devices = b.devices(); lastCount = devices.length()
                    JSONObject().put("ok", true).put("devices", devices)
                }
                "google_home_control" -> b.control(args).put("ok", true)
                else -> JSONObject().put("ok", false).put("error", "Unknown Google Home action")
            }
        } catch (e: Exception) {
            JSONObject().put("ok", false).put("error", (e.message ?: "Google Home did not complete the action").take(300))
        }
    }
}
