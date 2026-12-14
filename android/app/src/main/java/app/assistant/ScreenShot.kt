package app.assistant

import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * "What's on my screen?": the phone action `screenshot`. One picture of the screen, with the user's yes each time
 * (Android's own screen-share prompt), then it stops.
 *
 * PhoneActions hands the action here and goes on; this has its own worker, so a slow prompt never holds up timers
 * or calls. The flow: [request] → ScreenCaptureActivity (the system prompt) → ScreenCaptureService (one frame) →
 * [finish] answers `POST /v1/phone/actions/{id}`. The server waits up to 60 s; after 55 s this gives up.
 *
 * The voice card must not be in the picture: while it is on screen it registers a [Card], hides itself for the
 * capture and comes back after. With nothing of ours in front, a notification asks for a tap instead.
 */
object ScreenShot {
    private const val TAG = "ScreenShot"
    const val EXTRA_ID = "action_id"
    private const val NOTE_TAG = "screen_share"
    private const val NOTE_ID = 7301
    private const val GIVE_UP_MS = 55_000L
    private val io = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())

    /** The voice card, while it is in front. Called on the main thread. */
    interface Card {
        /** Make the card fully see-through (the activity stays alive). */
        fun hideForShot()
        /** Show the card again, back in its thinking state. */
        fun showAfterShot()
        /** Start the prompt from the card, so it opens in the card's task, over the same screen. */
        fun startShot(i: Intent)
    }

    @Volatile var card: Card? = null
    /** The one screen share running now (its action id), or null. */
    @Volatile var pendingId: String? = null
        private set
    val busy: Boolean get() = pendingId != null
    private var giveUp: Runnable? = null

    fun dropCard(c: Card) { if (card === c) card = null }

    fun isPending(id: String?): Boolean = id != null && id == pendingId

    fun fail(why: String): JSONObject = JSONObject().put("ok", false).put("error", why)

    fun captureIntent(ctx: Context, id: String): Intent = Intent(ctx, ScreenCaptureActivity::class.java).putExtra(EXTRA_ID, id)

    /** A `screenshot` action came (PhoneActions' worker). Returns at once; the answer is sent later. */
    fun request(ctx: Context, rawId: String) {
        val app = ctx.applicationContext
        val id = Safety.actionId(rawId) ?: run { Log.w(TAG, "dropped a screenshot with a bad id"); return }
        synchronized(this) {
            if (pendingId != null) {
                Log.i(TAG, "a screen share is already running")
                io.execute { answer(app, id, fail("Another screen share is already waiting for the user.")) }
                return
            }
            pendingId = id
        }
        Log.i(TAG, "screen share asked")
        main.post {
            val g = Runnable { Log.i(TAG, "the user did not share in time"); finish(app, id, fail("The screen was not shared in time.")) }
            giveUp = g
            main.postDelayed(g, GIVE_UP_MS)
            val c = card
            if (c != null) {
                c.hideForShot()
                try { c.startShot(captureIntent(app, id)); return@post } catch (e: Exception) { Log.w(TAG, "card could not start the prompt (${e.javaClass.simpleName})"); c.showAfterShot() }
            }
            if (inFront()) {
                try { app.startActivity(captureIntent(app, id).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); return@post } catch (e: Exception) { Log.w(TAG, "could not open the prompt (${e.javaClass.simpleName})") }
            }
            notifyTap(app, id)
        }
    }

    /** The share ended (a picture or a reason why not). Only the running share's id is answered, once. */
    fun finish(ctx: Context, id: String, out: JSONObject) {
        val app = ctx.applicationContext
        synchronized(this) {
            if (pendingId != id) return
            pendingId = null
        }
        main.post {
            giveUp?.let { main.removeCallbacks(it) }
            giveUp = null
            card?.showAfterShot()
            try { app.getSystemService(NotificationManager::class.java).cancel(NOTE_TAG, NOTE_ID) } catch (e: Exception) { }
        }
        io.execute { answer(app, id, out) }
    }

    private fun answer(ctx: Context, id: String, out: JSONObject) {
        val ok = out.optBoolean("ok")
        val code = Alarms.http(ctx, "POST", "/v1/phone/actions/" + Uri.encode(id), out.toString(), 30000).first
        // Never the picture itself: only whether it worked and how big it was.
        if (ok) Log.i(TAG, "sent the screen ${out.optInt("width")}x${out.optInt("height")}, server answered $code")
        else Log.i(TAG, "said no picture (${out.optString("error")}), server answered $code")
    }

    /** One of our screens is in front, so Android lets us open the prompt now. */
    private fun inFront(): Boolean {
        val me = ActivityManager.RunningAppProcessInfo().also { ActivityManager.getMyMemoryState(it) }
        return me.importance <= ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND
    }

    /** The app is in the background: a high-priority notification; a tap opens the prompt for this action. */
    private fun notifyTap(ctx: Context, id: String) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(PhoneActions.CH, ctx.getString(R.string.ch_phone_actions), NotificationManager.IMPORTANCE_HIGH))
        val pi = PendingIntent.getActivity(ctx, NOTE_ID, captureIntent(ctx, id).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val title = ctx.getString(R.string.shot_note_title)
        val n = Notification.Builder(ctx, PhoneActions.CH)
            .setSmallIcon(R.drawable.ic_stat_assistx)
            .setContentTitle(title)
            .setStyle(Notification.BigTextStyle().bigText(title))
            .setContentIntent(pi)
            .setAutoCancel(true)
            .setTimeoutAfter(GIVE_UP_MS)
            .setCategory(Notification.CATEGORY_REMINDER)
            .build()
        try { nm.notify(NOTE_TAG, NOTE_ID, n); Log.i(TAG, "asked by notification") } catch (e: SecurityException) {
            Log.w(TAG, "notifications are off")
            finish(ctx, id, fail("The phone could not ask: the app's notifications are off."))
        }
    }
}
