package app.assistant

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CalendarContract
import android.util.Log
import org.json.JSONObject
import java.util.TimeZone
import java.util.concurrent.Executors

/**
 * Reads the calendars already on the phone (school, sports, work, shared ones) so the assistant sees them too.
 * Read only, from visible calendars, for a day ago to two weeks ahead; cancelled and declined entries are left
 * out. What is sent and how it is cut is in [CalendarPayload].
 *
 * When: the app comes to the front, and the existing ~15 minute alarm sync (AlarmReceiver). No alarm, wake lock
 * or service of its own. It only sends when the entries changed or 6 hours passed. Off (or the permission taken
 * away): one `DELETE /v1/calendar/phone`, then nothing.
 */
object CalendarSync {
    private const val TAG = "CalendarSync"
    const val KEY_ON = "cal_sync"
    private val io = Executors.newSingleThreadExecutor()
    /** The page wants to hear about changes (set by MainActivity): the state JSON as text. */
    @Volatile var listener: ((String) -> Unit)? = null

    private fun app(ctx: Context) = ctx.getSharedPreferences("app", Context.MODE_PRIVATE)
    private fun st(ctx: Context) = ctx.getSharedPreferences("calendar", Context.MODE_PRIVATE)

    fun on(ctx: Context): Boolean = app(ctx).getBoolean(KEY_ON, false)
    fun granted(ctx: Context): Boolean = ctx.checkSelfPermission(Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED

    /** `{"on":bool,"granted":bool,"count":int,"last_sync":"ISO or empty","error":"text or empty"}` */
    fun state(ctx: Context): String {
        val s = st(ctx)
        return JSONObject().put("on", on(ctx)).put("granted", granted(ctx)).put("count", s.getInt("count", 0))
            .put("last_sync", s.getString("last_sync", "") ?: "").put("error", s.getString("error", "") ?: "").toString()
    }

    private fun changed(ctx: Context) { listener?.invoke(state(ctx)) }

    /** The switch. On sends at once; off asks the server to forget the phone's calendar. */
    fun setOn(ctx: Context, on: Boolean) {
        app(ctx).edit().putBoolean(KEY_ON, on).apply()
        st(ctx).edit().putString("error", "").putLong("fail_at", 0).apply()
        Log.i(TAG, if (on) "turned on" else "turned off")
        syncAsync(ctx, force = true)
    }

    /** Turning on was refused at the permission prompt. */
    fun denied(ctx: Context) {
        app(ctx).edit().putBoolean(KEY_ON, false).apply()
        st(ctx).edit().putString("error", ctx.getString(R.string.cal_err_denied)).apply()
        Log.i(TAG, "calendar permission refused")
        changed(ctx)
    }

    fun syncAsync(ctx: Context, force: Boolean = false) {
        val a = ctx.applicationContext
        io.execute { syncNow(a, force) }
    }

    /** Runs on the caller's background thread (AlarmReceiver's sync thread, or [io]). */
    fun syncNow(ctx: Context, force: Boolean = false) {
        val tell = try { sync(ctx, force) } catch (e: Exception) { Log.w(TAG, "sync failed (${e.javaClass.simpleName})"); false }
        if (tell) changed(ctx)
    }

    /** True when the page should hear about it (something was sent, deleted or failed). */
    @Synchronized
    private fun sync(ctx: Context, force: Boolean): Boolean {
        if (Alarms.token(ctx).isEmpty()) return false
        val s = st(ctx)
        val now = System.currentTimeMillis()
        if (!on(ctx) || !granted(ctx)) {
            val lostPermission = on(ctx)
            if (lostPermission && s.getString("error", "").isNullOrEmpty()) s.edit().putString("error", ctx.getString(R.string.cal_err_permission)).apply()
            if (!s.getBoolean("sent", false)) return force || lostPermission
            if (!force && s.getLong("fail_at", 0).let { it > 0 && now >= it && now - it < CalendarPayload.RETRY_MS }) return false
            val code = Alarms.http(ctx, "DELETE", "/v1/calendar/phone", null, 15000).first
            if (code in 200..299 || code == 404) {
                s.edit().putBoolean("sent", false).putInt("count", 0).putString("hash", "").putLong("fail_at", 0).apply()
                Log.i(TAG, "server copy removed ($code)")
            } else {
                s.edit().putLong("fail_at", now).apply()
                Log.w(TAG, "remove answered $code; tries again later")
            }
            return true
        }
        val from = now - CalendarPayload.BACK_MS
        val to = now + CalendarPayload.AHEAD_MS
        val tz = TimeZone.getDefault().id
        val rows = try { read(ctx, from, to) } catch (e: SecurityException) {
            s.edit().putString("error", ctx.getString(R.string.cal_err_permission)).apply()
            Log.w(TAG, "calendar permission gone")
            return true
        } catch (e: Exception) {
            s.edit().putString("error", ctx.getString(R.string.cal_err_read)).apply()
            Log.w(TAG, "could not read calendars (${e.javaClass.simpleName})")
            return true
        }
        val events = CalendarPayload.events(rows)
        val hash = CalendarPayload.hash(tz, events)
        if (!CalendarPayload.due(now, hash, s.getString("hash", null), s.getLong("sent_at", 0), s.getLong("fail_at", 0), force)) {
            Log.d(TAG, "skipped: unchanged and sent lately")
            return false
        }
        val (code, text) = Alarms.http(ctx, "POST", "/v1/calendar/phone", CalendarPayload.json(from, to, tz, events), 15000)
        if (code in 200..299) {
            val stored = try { JSONObject(text).optInt("stored", events.size) } catch (e: Exception) { events.size }
            s.edit().putBoolean("sent", true).putString("hash", hash).putLong("sent_at", now).putLong("fail_at", 0).putInt("count", stored)
                .putString("last_sync", java.time.Instant.ofEpochMilli(now).toString()).putString("error", "").apply()
            Log.i(TAG, "sent ${events.size} entries from ${rows.size} rows, server kept $stored")
        } else {
            val why = if (code == -1) ctx.getString(R.string.cal_err_offline) else ctx.getString(R.string.cal_err_server, code)
            s.edit().putLong("fail_at", now).putString("error", why).apply()
            Log.w(TAG, "send answered $code; tries again later")
        }
        return true
    }

    /** Instances in [from, to] from visible calendars, not cancelled, not declined. No description, attendees or emails. */
    private fun read(ctx: Context, from: Long, to: Long): List<CalendarPayload.Row> {
        val uri = CalendarContract.Instances.CONTENT_URI.buildUpon().also { ContentUris.appendId(it, from); ContentUris.appendId(it, to) }.build()
        val cols = arrayOf(
            CalendarContract.Instances.EVENT_ID, CalendarContract.Instances.BEGIN, CalendarContract.Instances.END,
            CalendarContract.Instances.ALL_DAY, CalendarContract.Instances.TITLE, CalendarContract.Instances.EVENT_LOCATION,
            CalendarContract.Instances.CALENDAR_DISPLAY_NAME,
        )
        val sel = "${CalendarContract.Instances.VISIBLE} = 1" +
            " AND (${CalendarContract.Instances.STATUS} IS NULL OR ${CalendarContract.Instances.STATUS} != ${CalendarContract.Events.STATUS_CANCELED})" +
            " AND (${CalendarContract.Instances.SELF_ATTENDEE_STATUS} IS NULL OR ${CalendarContract.Instances.SELF_ATTENDEE_STATUS} != ${CalendarContract.Attendees.ATTENDEE_STATUS_DECLINED})"
        val out = ArrayList<CalendarPayload.Row>()
        ctx.contentResolver.query(uri, cols, sel, null, "${CalendarContract.Instances.BEGIN} ASC")?.use { c ->
            // Far more than are sent: the pure part sorts and keeps the soonest 600.
            while (c.moveToNext() && out.size < 5000) {
                out.add(CalendarPayload.Row(c.getLong(0), c.getLong(1), c.getLong(2), c.getInt(3) != 0,
                    if (c.isNull(4)) null else c.getString(4), if (c.isNull(5)) null else c.getString(5), if (c.isNull(6)) null else c.getString(6)))
            }
        }
        return out
    }
}
