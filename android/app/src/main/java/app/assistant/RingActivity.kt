package app.assistant

import android.app.Activity
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextClock
import android.widget.TextView
import org.json.JSONObject

/** The full-screen card while an alarm rings: the time, the label, Snooze and Stop. Shows over the lock screen. */
class RingActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setShowWhenLocked(true)
        setTurnScreenOn(true)
        // The screen stays on while the alarm rings, so the card never blanks under the sound.
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        window.setDecorFitsSystemWindows(false)
        // Back does not hide the card: the alarm is still ringing. Use Snooze or Stop.
        // onBackPressed is not called at target SDK 36, so register the callback.
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT) { backHint() }
        bind()
        // After the window is attached: before that, TalkBack drops the announcement.
        window.decorView.post { if (!isFinishing) announce() }
    }

    /** Font size or rotation changed: rebuild the card so the text follows. */
    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        bind()
    }

    /** A second alarm while the card is open: show its words, not the first one's. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        bind()
        announce()
    }

    private fun bind() {
        val now = RingService.current?.let { JSONObject(it) }
        if (now == null) { finish(); return }
        val dp = resources.displayMetrics.density
        val ink = getColor(R.color.dark_ink)
        fun pill(label: String, solid: Boolean, go: () -> Unit) = Button(this).apply {
            text = label
            textSize = 20f
            isAllCaps = false
            minHeight = (64 * dp).toInt()
            setTextColor(if (solid) getColor(R.color.dark_on_ink) else ink)
            val shape = GradientDrawable().apply {
                cornerRadius = 40 * dp
                setColor(if (solid) ink else getColor(R.color.dark_raised))
                if (!solid) setStroke((2 * dp).toInt().coerceAtLeast(2), getColor(R.color.dark_mute))
            }
            // A ripple on top keeps a visible pressed state.
            background = RippleDrawable(ColorStateList.valueOf(0x33808080), shape, null)
            stateListAnimator = null
            setPaddingRelative((24 * dp).toInt(), (18 * dp).toInt(), (24 * dp).toInt(), (18 * dp).toInt())
            setOnClickListener { go() }
        }
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPaddingRelative((32 * dp).toInt(), (24 * dp).toInt(), (32 * dp).toInt(), (24 * dp).toInt())
        }
        // The clock keeps time while it rings, follows the 12 or 24 hour setting, and shrinks instead of clipping.
        box.addView(TextClock(this).apply {
            format24Hour = "H:mm"
            format12Hour = "h:mm"
            maxLines = 1
            setAutoSizeTextTypeUniformWithConfiguration(48, 96, 2, TypedValue.COMPLEX_UNIT_SP)
            setTextColor(ink)
            typeface = Typeface.create("sans-serif-light", Typeface.NORMAL)
            gravity = Gravity.CENTER
        }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (160 * dp).toInt()))
        box.addView(TextView(this).apply {
            text = now.optString("text").ifBlank { getString(R.string.alarm) }
            textSize = 24f
            setTextColor(getColor(R.color.dark_mute))
            gravity = Gravity.CENTER
            setPadding(0, (8 * dp).toInt(), 0, (40 * dp).toInt())
        })
        val lp = { LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = (12 * dp).toInt() } }
        box.addView(pill(getString(R.string.alarm_stop), true) { send(RingService.ACTION_STOP) }, lp())
        box.addView(pill(getString(R.string.alarm_snooze, RingService.SNOOZE_MIN), false) { send(RingService.ACTION_SNOOZE) }, lp())
        // Scrolls when the screen is short (landscape, big text) so Snooze and Stop are always reachable.
        val scroll = ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(Color.BLACK)
            addView(box, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            setOnApplyWindowInsetsListener { v, i ->
                val b = i.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                v.setPadding(b.left, b.top, b.right, b.bottom)
                i
            }
        }
        setContentView(scroll)
        RingService.listener = { runOnUiThread { if (RingService.current == null) finish() } }
    }

    /** Back does nothing while it rings: say so, so it does not feel broken. */
    private fun backHint() = android.widget.Toast.makeText(this, R.string.alarm_back_hint, android.widget.Toast.LENGTH_SHORT).show()

    /** TalkBack users hear that it is ringing: once per alarm, not on a font or night change. */
    private fun announce() {
        val t = RingService.current?.let { JSONObject(it).optString("text") }.orEmpty().ifBlank { getString(R.string.alarm) }
        window.decorView.announceForAccessibility(t)
    }

    /** Android 12 only (SDK 31-32): later versions use the callback registered in onCreate. */
    @Suppress("DEPRECATION", "GestureBackNavigation")
    @android.annotation.SuppressLint("GestureBackNavigation")
    @Deprecated("Android 12 only")
    override fun onBackPressed() { backHint() }

    private fun send(action: String) {
        startService(Intent(this, RingService::class.java).setAction(action))
        finish()
    }

    override fun onDestroy() {
        RingService.listener = null
        super.onDestroy()
    }
}
