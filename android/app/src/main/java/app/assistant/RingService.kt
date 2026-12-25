package app.assistant

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.media.RingtoneManager
import android.net.Uri
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.VibrationEffect
import android.os.VibratorManager
import android.util.Log
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * Rings an alarm: the chosen sound on the alarm volume, getting louder, with vibration and a
 * full-screen card (RingActivity) until Stop or Snooze, or 10 minutes. Stop and Snooze are sent
 * to the server too, so every device stops and the server does not call it missed.
 */
class RingService : Service() {
    private val main = Handler(Looper.getMainLooper())
    /** Ends the service once the server has every Stop or Snooze. Apart from `main`, which quiet() clears. */
    private val after = Handler(Looper.getMainLooper())
    private val io = Executors.newSingleThreadExecutor()
    private var player: MediaPlayer? = null
    private var wake: PowerManager.WakeLock? = null
    private var jobId = ""
    private var text = ""
    private var sound = "default"
    private var volume = 0.15f
    /** Every alarm this ring stands for (job id to the time it rang for): one that comes while another rings takes over the card, and Stop or Snooze is for both. */
    private val stops = LinkedHashMap<String, Long>()
    /** Stops and Snoozes still on their way to the server. */
    private var sending = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> { finish("dismiss"); return START_NOT_STICKY }
            ACTION_SNOOZE -> { finish("snooze"); return START_NOT_STICKY }
        }
        quiet()
        jobId = intent?.getStringExtra("id") ?: ""
        text = intent?.getStringExtra("text") ?: getString(R.string.alarm)
        sound = intent?.getStringExtra("sound") ?: "default"
        if (jobId.isNotEmpty()) stops[jobId] = intent?.getLongExtra("at", 0L) ?: 0L
        startForeground(NOTE_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        wake?.let { if (it.isHeld) it.release() } // the alarm this one took over from
        wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "assistant:ring").also { it.acquire(RING_MS + 5000) }
        current = JSONObject().put("id", jobId).put("text", text).toString()
        play()
        try { startActivity(Intent(this, RingActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (e: Exception) { }
        main.postDelayed({ finish("missed") }, RING_MS)
        listener?.invoke()
        return START_NOT_STICKY
    }

    private fun soundUri(): Uri {
        val custom = Alarms.soundFile(this, sound)
        if (custom.exists() && custom.length() > 0) return Uri.fromFile(custom)
        if (sound == "default") return Uri.parse("android.resource://$packageName/raw/alarm_repeat") // the alarm's own loop
        val type = when (sound) { "chime", "gentle", "beep" -> RingtoneManager.TYPE_NOTIFICATION; else -> RingtoneManager.TYPE_ALARM }
        return RingtoneManager.getDefaultUri(type) ?: RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)
    }

    private fun play() {
        try {
            player = MediaPlayer().apply {
                setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
                setDataSource(this@RingService, soundUri())
                isLooping = true
                setVolume(volume, volume)
                prepare()
                start()
            }
        } catch (e: Exception) {
            player = null // no sound file worked; vibration and the card still show
        }
        main.post(louder)
        val buzz = VibrationEffect.createWaveform(longArrayOf(0, 600, 400, 600, 1400), 0)
        val vib = getSystemService(VibratorManager::class.java)?.defaultVibrator
        // Android 13+: mark it as an alarm, so it buzzes even when touch vibration is off. Android 12: the older call.
        if (android.os.Build.VERSION.SDK_INT >= 33) vib?.vibrate(buzz, android.os.VibrationAttributes.createForUsage(android.os.VibrationAttributes.USAGE_ALARM))
        else @Suppress("DEPRECATION") vib?.vibrate(buzz, AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).build())
    }

    /** Start soft and get louder over about 30 seconds. "gentle" stays softer. */
    private val louder = object : Runnable {
        override fun run() {
            val top = if (sound == "gentle") 0.6f else 1f
            volume = (volume + 0.03f).coerceAtMost(top)
            try { player?.setVolume(volume, volume) } catch (e: Exception) { }
            if (volume < top) main.postDelayed(this, 1000)
        }
    }

    private fun quiet() {
        main.removeCallbacksAndMessages(null)
        try { player?.stop() } catch (e: Exception) { }
        player?.release()
        player = null
        getSystemService(VibratorManager::class.java)?.defaultVibrator?.cancel()
        volume = 0.15f
    }

    /**
     * Stop ringing and tell the server, with the time this phone rang: its timer looks only every 15 seconds, so a quick
     * Stop often comes before it opened its own ring, and the time lets it keep the Stop anyway. The ringing notification
     * goes at once; the service and its wake lock stay until the server answered, so Android does not freeze the app
     * halfway through (that lost the Stop, and the server called the alarm missed 10 minutes later).
     */
    private fun finish(how: String) {
        quiet()
        val label = text
        val snd = sound
        val pending = stops.toList()
        stops.clear()
        current = null
        listener?.invoke()
        if (how == "missed") Alarms.notify(this, jobId, getString(R.string.alarm_missed, label), "alarm")
        if (how == "dismiss") Woke.alarmDismissed(applicationContext) // a morning alarm turned off: the morning brief
        stopForeground(STOP_FOREGROUND_REMOVE)
        val lock = wake
        wake = null
        // A snooze this phone made by itself (the server could not) is unknown to the server.
        val (local, tell) = pending.partition { it.first.startsWith("snooze-") }
        if (how == "snooze") local.forEach { (id, _) -> snoozeHere(id, label, snd) }
        if (how == "missed" || tell.isEmpty()) {
            lock?.let { if (it.isHeld) it.release() }
            stopWhenIdle()
            return
        }
        sending++
        val ctx = applicationContext
        io.execute {
            try {
                for ((id, rang) in tell) send(ctx, how, id, rang, label, snd)
            } finally {
                lock?.let { if (it.isHeld) it.release() }
                after.post { sending--; stopWhenIdle() }
            }
        }
    }

    /** One Stop or Snooze to the server. An older server answers 409 until its timer opens the ring: try again once, as after no answer. */
    private fun send(ctx: Context, how: String, id: String, rang: Long, label: String, snd: String) {
        val path = if (how == "snooze") "/v1/alarms/snooze" else "/v1/alarms/dismiss"
        val body = JSONObject().put("id", id).put("minutes", SNOOZE_MIN)
        if (rang > 0) body.put("at", rang / 1000)
        var code = Alarms.http(ctx, "POST", path, body.toString()).first
        if (code == 409 || code < 0 || code >= 500) {
            Thread.sleep(20_000)
            code = Alarms.http(ctx, "POST", path, body.toString()).first
        }
        if (code != 200) Log.w(TAG, "$how not taken by the server ($code)")
        if (how == "snooze") {
            if (code == 200) Alarms.syncAsync(ctx) // the server made the snoozed alarm; copy it
            else snoozeHere(id, label, snd)
        }
    }

    /** Snooze on this phone only: the server could not make the snoozed alarm. */
    private fun snoozeHere(id: String, label: String, snd: String) {
        val local = if (id.startsWith("snooze-")) id else "snooze-$id"
        Alarms.schedule(applicationContext, local, System.currentTimeMillis() + SNOOZE_MIN * 60_000L, label, "alarm", true, snd)
    }

    /** Nothing rings and every answer reached the server (or gave up): the service can end. */
    private fun stopWhenIdle() {
        if (current == null && sending == 0) stopSelf()
    }

    override fun onDestroy() {
        quiet()
        after.removeCallbacksAndMessages(null)
        io.shutdown()
        super.onDestroy()
    }

    private fun notification(): Notification {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, getString(R.string.ch_alarms), NotificationManager.IMPORTANCE_HIGH).apply { description = getString(R.string.ch_alarms_desc); setSound(null, null); enableVibration(false) })
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val stop = PendingIntent.getService(this, 10, Intent(this, RingService::class.java).setAction(ACTION_STOP), flags)
        val snooze = PendingIntent.getService(this, 11, Intent(this, RingService::class.java).setAction(ACTION_SNOOZE), flags)
        val full = PendingIntent.getActivity(this, 12, Intent(this, RingActivity::class.java), flags)
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_assistx)
            .setContentTitle(text)
            .setContentText(getString(R.string.alarm))
            .setCategory(Notification.CATEGORY_ALARM)
            .setOngoing(true)
            .setFullScreenIntent(full, true)
            .setContentIntent(full)
            .addAction(Notification.Action.Builder(Icon.createWithResource(this, R.drawable.ic_stat_assistx), getString(R.string.alarm_snooze, SNOOZE_MIN), snooze).build())
            .addAction(Notification.Action.Builder(Icon.createWithResource(this, R.drawable.ic_stat_assistx), getString(R.string.alarm_stop), stop).build())
            .build()
    }

    companion object {
        const val ACTION_STOP = "app.assistant.RING_STOP"
        const val ACTION_SNOOZE = "app.assistant.RING_SNOOZE"
        private const val CHANNEL = "alarms"
        private const val NOTE_ID = 9
        private const val TAG = "RingService"
        private const val RING_MS = 10 * 60_000L
        const val SNOOZE_MIN = 9

        /** The alarm ringing now ({id, text}), or null. */
        @Volatile var current: String? = null
        /** Called when ringing starts or stops, so the card can close. */
        @Volatile var listener: (() -> Unit)? = null
    }
}
