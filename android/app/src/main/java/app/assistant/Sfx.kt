package app.assistant

import android.app.NotificationManager
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.SoundPool

/**
 * Short sound effects (the files in the repo's "SOUND EFFECTS" folder, copied to res/raw): message sent, error,
 * approval asked, the voice screen opening and closing, and a soft loop while the voice screen waits for the answer.
 * They follow the phone's silent, vibrate and Do Not Disturb modes, the system volume, and one switch in Settings.
 */
object Sfx {
    private var pool: SoundPool? = null
    private val ids = java.util.concurrent.ConcurrentHashMap<String, Int>()
    /** Sample ids that finished loading. A sound asked for earlier waits and plays the moment it is ready. */
    private val loaded = HashSet<Int>()
    private val waiting = HashMap<Int, Float>() // guarded by `this`
    private var loop: MediaPlayer? = null
    private var focus: AudioFocusRequest? = null
    private var appCtx: Context? = null
    private val NAMES = mapOf("send" to "sfx_send", "error" to "sfx_error", "approval" to "sfx_approval", "live_start" to "live_start", "live_end" to "live_end")

    private val attrs = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()

    fun enabled(ctx: Context) = ctx.getSharedPreferences("app", Context.MODE_PRIVATE).getBoolean("sfx", true)
    fun setEnabled(ctx: Context, on: Boolean) { ctx.getSharedPreferences("app", Context.MODE_PRIVATE).edit().putBoolean("sfx", on).apply(); if (!on) stopLoop() }

    /** Loud enough to hear only in normal mode: not silent, not vibrate, not Do Not Disturb. */
    private fun allowed(ctx: Context): Boolean {
        if (!enabled(ctx) || ctx.getSystemService(AudioManager::class.java)?.ringerMode != AudioManager.RINGER_MODE_NORMAL) return false
        val nm = ctx.getSystemService(NotificationManager::class.java)
        return nm == null || nm.currentInterruptionFilter <= NotificationManager.INTERRUPTION_FILTER_ALL
    }

    /** Load the sounds early (when the app opens), so the first one is not lost. */
    fun warm(ctx: Context) { try { pool(ctx.applicationContext) } catch (e: Exception) { } }

    @Synchronized private fun pool(ctx: Context): SoundPool {
        pool?.let { return it }
        val p = SoundPool.Builder().setMaxStreams(4).setAudioAttributes(attrs).build()
        p.setOnLoadCompleteListener { sp, id, status ->
            if (status == 0) {
                val v = synchronized(this) { loaded.add(id); waiting.remove(id) }
                if (v != null) sp.play(id, v, v, 1, 0, 1f)
            }
        }
        for ((name, res) in NAMES) {
            val id = ctx.resources.getIdentifier(res, "raw", ctx.packageName)
            if (id != 0) ids[name] = p.load(ctx, id, 1)
        }
        pool = p
        return p
    }

    /** Play one effect by name: send, error, approval, live_start, live_end. */
    fun play(ctx: Context, name: String, volume: Float = 0.6f) {
        if (!allowed(ctx)) return
        try {
            val p = pool(ctx.applicationContext)
            val v = volume // the stream already follows the phone volume
            synchronized(this) { ids[name] }?.let { id ->
                val ready = synchronized(this) { if (id in loaded) true else { waiting[id] = v; false } }
                if (ready) p.play(id, v, v, 1, 0, 1f)
            }
        } catch (e: Exception) { /* no sound is better than a crash */ }
    }

    /** A soft loop, for the voice screen while it works on the answer. Other audio turns down while it plays. */
    @Synchronized fun startLoop(ctx: Context, volume: Float = 0.3f) {
        if (!allowed(ctx) || loop != null) return
        try {
            val res = ctx.resources.getIdentifier("live_loop", "raw", ctx.packageName)
            if (res == 0) return
            val am = ctx.getSystemService(AudioManager::class.java) ?: return
            appCtx = ctx.applicationContext
            focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK).setAudioAttributes(attrs).setOnAudioFocusChangeListener(::onFocus).build().also { am.requestAudioFocus(it) }
            loop = MediaPlayer.create(ctx.applicationContext, res, attrs, am.generateAudioSessionId())?.apply {
                isLooping = true
                setVolume(volume, volume)
                start()
            }
        } catch (e: Exception) { loop = null }
    }

    /** Called on the main thread when another app takes the audio for good or for a while. */
    @Volatile var onFocusLost: (() -> Unit)? = null

    private fun onFocus(change: Int) {
        when (change) {
            AudioManager.AUDIOFOCUS_LOSS, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> { stopLoop(); onFocusLost?.invoke() }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> synchronized(this) { try { loop?.setVolume(0.08f, 0.08f) } catch (e: Exception) { } }
            AudioManager.AUDIOFOCUS_GAIN -> synchronized(this) { try { loop?.setVolume(0.3f, 0.3f) } catch (e: Exception) { } }
        }
    }

    @Synchronized fun stopLoop() {
        try { loop?.stop() } catch (e: Exception) { }
        try { loop?.release() } catch (e: Exception) { }
        loop = null
        focus?.let { f -> try { appCtx?.getSystemService(AudioManager::class.java)?.abandonAudioFocusRequest(f) } catch (e: Exception) { } }
        focus = null
    }

    /** Let go of the sound pool when the app is out of sight; it loads again on the next sound. */
    @Synchronized fun release() { pool?.release(); pool = null; ids.clear(); loaded.clear(); waiting.clear() }
}
