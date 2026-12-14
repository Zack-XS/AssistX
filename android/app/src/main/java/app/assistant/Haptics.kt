package app.assistant

import android.content.Context
import android.os.VibrationEffect
import android.os.VibratorManager

/**
 * One small feel for each kind of moment, shared by the app page (MainActivity) and the voice card (AssistActivity).
 * On phones with a good motor these are crisp "primitives" (short, tuned taps); on others the same moment falls
 * back to a plain predefined effect.
 *
 * Names follow docs/design/haptics.md: tick: any tap or tab · click: a main button or switch · confirm: done
 * reject: it failed (two knocks) · heavy: long press · attention: needs a look · beat: the voice card's soft
 * "still thinking" pulse. The old names (select, toggle, success, error, warn) still work.
 *
 * Nothing buzzes when the Vibration switch (`haptics` pref) or the phone's touch feedback is off, the screen is off,
 * a call is on, Do Not Disturb is on, or a weak one comes within 100 ms of the last buzz.
 */
object Haptics {
    private var lastHaptic = 0L
    private var primitives: HashSet<Int>? = null

    fun enabled(ctx: Context): Boolean = ctx.getSharedPreferences("app", Context.MODE_PRIVATE).getBoolean("haptics", true)

    @Synchronized
    fun play(ctx: Context, kind: String) {
        if (!enabled(ctx)) return
        if (!(ctx.getSystemService(android.os.PowerManager::class.java)?.isInteractive ?: true)) return // screen off
        if (ctx.getSystemService(android.media.AudioManager::class.java)?.mode.let { it == android.media.AudioManager.MODE_IN_CALL || it == android.media.AudioManager.MODE_IN_COMMUNICATION }) return // on a call
        if (android.provider.Settings.System.getInt(ctx.contentResolver, android.provider.Settings.System.HAPTIC_FEEDBACK_ENABLED, 1) == 0) return
        // Do Not Disturb (priority only, alarms only or total silence): no UI buzz. Alarms buzz on their own path.
        if (ctx.getSystemService(android.app.NotificationManager::class.java)?.currentInterruptionFilter.let { it != null && it >= android.app.NotificationManager.INTERRUPTION_FILTER_PRIORITY }) return
        val nowMs = android.os.SystemClock.uptimeMillis()
        // A weak tick right after another buzz is dropped; confirm, reject, heavy and attention always play.
        val weak = kind == "tick" || kind == "click" || kind == "select" || kind == "toggle" || kind == "beat"
        if (weak && nowMs - lastHaptic < 100) return
        val v = ctx.getSystemService(VibratorManager::class.java)?.defaultVibrator ?: return
        if (!v.hasVibrator()) return
        lastHaptic = nowMs
        val prims = primitives ?: HashSet<Int>().also { s -> for (p in 1..8) if (v.areAllPrimitivesSupported(p)) s.add(p); primitives = s } // asked once, not on every buzz
        fun comp(vararg parts: Triple<Int, Float, Int>): VibrationEffect? {
            if (!parts.all { it.first in prims }) return null
            val c = VibrationEffect.startComposition()
            for ((prim, scale, delay) in parts) c.addPrimitive(prim, scale, delay)
            return c.compose()
        }
        val C = VibrationEffect.Composition.PRIMITIVE_CLICK
        val T = VibrationEffect.Composition.PRIMITIVE_TICK
        val L = VibrationEffect.Composition.PRIMITIVE_LOW_TICK
        val rise = VibrationEffect.Composition.PRIMITIVE_QUICK_RISE
        fun pre(e: Int) = VibrationEffect.createPredefined(e)
        val fx = when (kind) {
            "click", "toggle" -> comp(Triple(C, 0.7f, 0)) ?: pre(VibrationEffect.EFFECT_CLICK)
            "confirm", "success" -> comp(Triple(T, 0.6f, 0), Triple(C, 0.9f, 70)) ?: pre(VibrationEffect.EFFECT_DOUBLE_CLICK)
            "reject", "error" -> comp(Triple(C, 0.9f, 0), Triple(C, 0.7f, 90)) ?: pre(VibrationEffect.EFFECT_DOUBLE_CLICK)
            "heavy" -> comp(Triple(C, 1f, 0), Triple(T, 0.5f, 40)) ?: pre(VibrationEffect.EFFECT_HEAVY_CLICK)
            "attention", "warn" -> comp(Triple(rise, 0.6f, 0), Triple(C, 0.9f, 40)) ?: pre(VibrationEffect.EFFECT_HEAVY_CLICK)
            "beat" -> comp(Triple(L, 0.35f, 0)) ?: pre(VibrationEffect.EFFECT_TICK) // softer than a tick: it repeats
            else -> comp(Triple(if (kind == "select") L else T, 0.6f, 0)) ?: pre(VibrationEffect.EFFECT_TICK) // tick, select
        }
        // With a usage, the phone's touch-feedback setting and Do Not Disturb are respected.
        if (android.os.Build.VERSION.SDK_INT >= 33) v.vibrate(fx, android.os.VibrationAttributes.createForUsage(android.os.VibrationAttributes.USAGE_TOUCH))
        else v.vibrate(fx, android.media.AudioAttributes.Builder().setUsage(android.media.AudioAttributes.USAGE_ASSISTANCE_SONIFICATION).build())
    }
}
