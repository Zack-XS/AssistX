package app.assistant

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject
import java.util.Locale
import java.util.concurrent.Executors

/**
 * The voice card. It opens when you hold the home or power button (with AssistX as the phone's
 * assistant), when you say "AssistX" (WakeService), or from the app. It listens at once, sends
 * what you said to your server, shows the answer and reads it out.
 *
 * There is no panel and no buttons: only the edge glow and the words. In Developer settings a line
 * says whose turn it is. The window starts see-through; after half a second the veil, the glow and
 * the words come in. Tap the screen to talk, tap again to stop. Back closes it.
 */
class AssistActivity : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private val io = Executors.newSingleThreadExecutor()
    /** Fetching a voice must never wait behind `io`: `io` can be busy waiting for the user to answer a question out loud. */
    private val net = Executors.newCachedThreadPool()
    private var rec: SpeechRecognizer? = null
    private var tts: TextToSpeech? = null
    private lateinit var heard: TextView
    private lateinit var answer: TextView
    private lateinit var turnLabel: TextView
    private lateinit var glow: VoiceGlow
    private lateinit var veil: View
    private lateinit var column: LinearLayout
    private lateinit var rootView: View
    private var pulse: android.animation.ObjectAnimator? = null
    private var revealAnim: android.animation.ValueAnimator? = null
    private var revealed = false
    private var closing = false

    private enum class MicState { TALK, LISTENING, THINKING }

    private val prefs by lazy { getSharedPreferences("app", MODE_PRIVATE) }
    private var devMode = false
    private var speechOn = true

    /** True while the assistant's voice is playing, so the turn line can say so. */
    private var speaking = false
        set(v) { field = v; updateTurn() }

    /** Whose turn it is. While it is listening the glow breathes with your voice. */
    private var micState: MicState = MicState.TALK
        set(v) { field = v; updateTurn() }

    private fun updateTurn() {
        if (!::turnLabel.isInitialized) return
        if (!revealed) { turnLabel.text = ""; turnLabel.visibility = View.GONE; return }
        val showTurns = devMode
        turnLabel.text = when {
            speaking -> if (showTurns) getString(R.string.voice_turn_speaking) else ""
            busy || micState == MicState.THINKING -> if (showTurns) getString(R.string.voice_turn_thinking) else ""
            micState == MicState.LISTENING -> if (showTurns) getString(R.string.voice_turn_listening) else ""
            else -> getString(R.string.voice_tap_to_talk)
        }
        turnLabel.visibility = if (turnLabel.text.isEmpty()) View.GONE else View.VISIBLE
    }

    private fun dp(v: Float) = v * resources.displayMetrics.density
    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    /** Someone is waiting for the next thing the user says (a question the assistant asked). */
    private var awaiting: ((String?) -> Unit)? = null

    /** What you said. A change fades in and the box grows or shrinks smoothly. */
    private var heardText: String = ""
        set(v) {
            if (v == field) return
            field = v
            settle()
            heard.text = v
            if (animsOff()) { heard.animate().cancel(); heard.alpha = 1f } else {
                heard.alpha = 0.5f
                heard.animate().alpha(1f).setStartDelay(0).setDuration(220).start()
            }
        }

    /** A status or error: shown, and said once to TalkBack. Partial words never come through here, so they stay silent. */
    private fun status(text: String) {
        val same = text == heard.text.toString() // a retry of "Listening…" would repeat; the opening one is read when the view gets focus
        heardText = text
        if (!same) heard.announceForAccessibility(text)
    }

    /** The phone's "remove animations" setting: no glide, no word-by-word fade. */
    private var noAnim = false
    private fun readAnimsOff() { noAnim = android.provider.Settings.Global.getFloat(contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
    private fun animsOff() = noAnim

    /** The answer. "Thinking" breathes; a real answer appears word by word. It never moves. */
    private var answerText: String = ""
        set(v) {
            if (v == field) return
            field = v
            pulse?.cancel(); pulse = null
            settle()
            answer.text = v
            val thinking = v == getString(R.string.voice_thinking) && busy // a server reply with these words is a real answer
            if (thinking) {
                Sfx.startLoop(this) // a soft loop while it works; it stops the moment words arrive
                startBeat() // and a soft heartbeat on the motor, with the same life
                glow.idle = 0.38f // a slow, brighter glow while it works
                if (!animsOff()) pulse = android.animation.ObjectAnimator.ofFloat(answer, "alpha", 1f, 0.35f).apply {
                    duration = 1400; repeatMode = android.animation.ValueAnimator.REVERSE; repeatCount = android.animation.ValueAnimator.INFINITE
                    interpolator = android.view.animation.AccelerateDecelerateInterpolator(); start()
                }
            } else {
                Sfx.stopLoop()
                stopBeat()
                answer.alpha = 1f
                answer.translationY = 0f
                // Not announced here: the app's own voice reads the answer aloud (TalkBack would talk over it).
                glow.idle = 0.22f
                reveal(v)
            }
        }

    /** A word whose colour (and so its fade) can change after the text is laid out. */
    private class WordFade(var color: Int) : android.text.style.CharacterStyle() {
        override fun updateDrawState(tp: android.text.TextPaint) { tp.color = color }
    }

    /** The words appear one after another, each fading in softly. The text is laid out at once, so nothing jumps. */
    private fun reveal(text: String) {
        revealAnim?.cancel()
        val words = Regex("\\S+").findAll(text).map { it.range }.toList()
        if (words.isEmpty() || animsOff()) return // the plain text is already shown
        val full = answer.currentTextColor
        val rgb = full and 0x00FFFFFF
        val peak = android.graphics.Color.alpha(full)
        val sp = android.text.SpannableString(text)
        val fades = words.map { r -> WordFade(rgb).also { sp.setSpan(it, r.first, r.last + 1, android.text.Spannable.SPAN_EXCLUSIVE_EXCLUSIVE) } }
        answer.text = sp
        val n = fades.size
        var from = 0
        revealAnim = android.animation.ValueAnimator.ofFloat(0f, n + 3f).apply {
            duration = (n * 90L).coerceIn(500L, 3200L)
            interpolator = android.view.animation.LinearInterpolator()
            addUpdateListener { va ->
                val pos = va.animatedValue as Float
                // Only the few words still fading change; words already full are never touched again.
                val to = minOf(n - 1, pos.toInt())
                for (i in from..to) {
                    val k = ((pos - i) / 3f).coerceIn(0f, 1f) // each word fades over three words' time
                    fades[i].color = (((peak * (k * k * (3f - 2f * k))).toInt()) shl 24) or rgb
                }
                from = maxOf(from, minOf(n, Math.ceil((pos - 3f).toDouble()).toInt()))
                if (to >= 0) answer.invalidate()
            }
            start()
        }
    }

    /** Let the layout change (a longer line, an answer arriving) glide instead of jump. */
    private fun settle() {
        if (animsOff() || !::column.isInitialized) return
        val tr = android.transition.TransitionSet().setOrdering(android.transition.TransitionSet.ORDERING_TOGETHER)
            .addTransition(android.transition.ChangeBounds()).addTransition(android.transition.Fade())
            .setDuration(260).setInterpolator(android.view.animation.DecelerateInterpolator(1.4f))
        android.transition.TransitionManager.beginDelayedTransition(column, tr)
    }

    // ---------- haptics ----------

    /** One buzz with the app's rules (the Vibration switch, screen on, no call, Do Not Disturb): [Haptics]. */
    private fun buzz(kind: String) = Haptics.play(this, kind)

    private var beatUntil = 0L
    /** The "still thinking" heartbeat: one soft low tick about every 1.4 s, never longer than 45 s. */
    private val beat = object : Runnable {
        override fun run() {
            if (isFinishing || isDestroyed || shotHidden || android.os.SystemClock.uptimeMillis() > beatUntil) return
            buzz("beat")
            main.postDelayed(this, BEAT_MS)
        }
    }

    private fun startBeat() {
        main.removeCallbacks(beat)
        if (!Haptics.enabled(this)) return // the Vibration switch is off: not even a timer
        beatUntil = android.os.SystemClock.uptimeMillis() + BEAT_MAX_MS
        main.postDelayed(beat, BEAT_MS)
    }

    private fun stopBeat() = main.removeCallbacks(beat)

    /** How the last turn ended, for its buzz: confirm (an answer), reject (an error), attention (it needs a tap). */
    @Volatile private var outcome = "confirm"
    private fun failed(text: String): Pair<String, Boolean> { outcome = "reject"; return text to false }

    // ---------- out of the picture for a screenshot ----------

    /** Hidden while the phone takes a picture of the screen (the "screenshot" phone action). */
    private var shotHidden = false

    private val shotCard = object : ScreenShot.Card {
        override fun hideForShot() {
            shotHidden = true
            stopBeat()
            Sfx.stopLoop()
            rootView.visibility = View.INVISIBLE // the window is see-through already: nothing of the card is left
            glow.paused = true
        }

        override fun showAfterShot() {
            if (!shotHidden) return
            shotHidden = false
            rootView.visibility = View.VISIBLE
            glow.paused = !revealed
            // Back to its thinking state: the loop and the heartbeat, while the turn still runs.
            if (busy && answerText == getString(R.string.voice_thinking)) { Sfx.startLoop(this@AssistActivity); startBeat() }
        }

        override fun startShot(i: Intent) = startActivity(i)
    }

    override fun onResume() {
        super.onResume()
        ScreenShot.card = shotCard
    }

    override fun onPause() {
        // The share prompt covers the card for a moment: it stays registered until the picture is taken.
        if (!ScreenShot.busy) ScreenShot.dropCard(shotCard)
        super.onPause()
    }

    /** Opened by the wake word: a short buzz says it heard you. */
    private var fromWake = false

    private var busy = false
    private var retries = 0
    private var attempt = -1
    private var ready = false
    private var startSounded = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        readAnimsOff()
        devMode = prefs.getBoolean(MainActivity.KEY_DEV_MODE, false)
        fromWake = intent?.getBooleanExtra(EXTRA_WAKE, false) == true
        speechOn = prefs.getBoolean(MainActivity.KEY_VOICE_SPEECH, true)
        setShowWhenLocked(true)
        setTurnScreenOn(true)
        window.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        // No system slide: the window is see-through for half a second, then our own animation runs.
        if (Build.VERSION.SDK_INT >= 34) {
            overrideActivityTransition(android.app.Activity.OVERRIDE_TRANSITION_OPEN, 0, 0)
            overrideActivityTransition(android.app.Activity.OVERRIDE_TRANSITION_CLOSE, 0, 0)
        } else {
            @Suppress("DEPRECATION") overridePendingTransition(0, 0)
        }
        WakeService.pauseFor(this, true) // the wake word listener lets go of the microphone

        heard = TextView(this).apply {
            gravity = Gravity.CENTER
            setTextColor(0xCCFFFFFF.toInt())
            textSize = 20f
            setLineSpacing(0f, 1.12f)
            setShadowLayer(8f, 0f, 2f, 0x99000000.toInt())
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        }
        answer = TextView(this).apply {
            gravity = Gravity.CENTER
            setTextColor(0xF2FFFFFF.toInt())
            textSize = 22f
            setLineSpacing(0f, 1.18f)
            setShadowLayer(8f, 0f, 2f, 0x99000000.toInt())
            setPadding(0, dp(14), 0, 0)
        }
        val scroll = ScrollView(this).apply {
            isFillViewport = false
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(heard, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
                addView(answer, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            })
        }
        turnLabel = TextView(this).apply {
            gravity = Gravity.CENTER
            setTextColor(0x99FFFFFF.toInt())
            textSize = 13f
            letterSpacing = 0.06f
            setShadowLayer(6f, 0f, 1f, 0x99000000.toInt())
            setPadding(0, dp(18), 0, 0)
        }
        column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            addView(turnLabel)
        }
        column.alpha = 0f
        glow = VoiceGlow(this)
        glow.paused = true
        Sfx.onFocusLost = { main.post { glow.ducked = true } } // another app has the audio: dim the glow
        veil = View(this).apply {
            background = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(0x80000000.toInt(), 0xCC000000.toInt()))
            alpha = 0f
        }
        val content = FrameLayout(this)
        content.addView(column, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER))
        content.setPadding(dp(30), dp(30), dp(30), dp(30))
        // Keep clear of the bars, the camera cutout and rounded corners (landscape and 3-button navigation too).
        content.setOnApplyWindowInsetsListener { v, i ->
            val b = i.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout())
            v.setPadding(b.left + dp(30), b.top + dp(30), b.right + dp(30), b.bottom + dp(30))
            i
        }
        val root = FrameLayout(this)
        root.addView(veil, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.addView(glow, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.addView(content, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.setOnClickListener { onScreenTap() }
        setContentView(root)
        rootView = root
        updateTurn()

        tts = TextToSpeech(this) {
            if (it == TextToSpeech.SUCCESS) {
                tts?.language = Locale.getDefault()
                // After a spoken question, the microphone opens by itself so the user can just answer.
                tts?.setOnUtteranceProgressListener(object : android.speech.tts.UtteranceProgressListener() {
                    override fun onStart(id: String?) { if (id != LISTEN_AFTER) speaking = true }
                    @Deprecated("Deprecated in Java") override fun onError(id: String?) {
                        speaking = false
                        if (id == LISTEN_AFTER) main.post { awaiting?.let { awaiting = null; it(null) } }
                    }
                    override fun onDone(id: String?) {
                        speaking = false
                        if (id == LISTEN_AFTER) main.post { if (!isFinishing) listen() }
                    }
                })
            }
        }
        val connected = Alarms.token(this).isNotEmpty()
        if (!connected) heard.post { status(getString(R.string.voice_connect_first)) }
        // See-through for half a second, then the animation. Listening starts with it, so the user knows to speak.
        val handover = if (WakeService.active) WakeService.HANDOVER_MS else 0L
        if (animsOff()) {
            revealNow()
            if (connected) main.postDelayed({ listen() }, handover)
        } else {
            main.postDelayed({ revealNow(); if (connected) main.postDelayed({ listen() }, handover) }, 500)
        }
    }

    /** The half-second see-through is over: fade the veil and the words, and light the glow. */
    private fun revealNow() {
        if (revealed || isFinishing) return
        revealed = true
        glow.paused = false
        if (fromWake) { fromWake = false; buzz("confirm") }
        if (animsOff()) {
            veil.alpha = 1f; column.alpha = 1f
            updateTurn()
            return
        }
        column.alpha = 0f
        veil.animate().alpha(1f).setDuration(380).start()
        column.animate().alpha(1f).setDuration(480).setInterpolator(android.view.animation.DecelerateInterpolator(1.5f)).start()
        updateTurn()
    }

    /** Tap to talk, tap to stop. Tapping while the assistant speaks interrupts it and listens. */
    private fun onScreenTap() {
        if (!revealed || busy) return
        if (Alarms.token(this).isEmpty()) { status(getString(R.string.voice_connect_first)); return }
        when (micState) {
            MicState.TALK -> listen()
            MicState.LISTENING -> {
                try { rec?.cancel() } catch (e: Exception) {}
                glow.listening = false
                micState = MicState.TALK
            }
            MicState.THINKING -> {}
        }
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        heard.textSize = 20f
        answer.textSize = 22f
    }

    override fun finish() {
        if (isFinishing) { super.finish(); return }
        if (closing) return
        stopBeat()
        Sfx.play(this, "live_end")
        if (Build.VERSION.SDK_INT >= 34) overrideActivityTransition(android.app.Activity.OVERRIDE_TRANSITION_CLOSE, 0, 0)
        else @Suppress("DEPRECATION") { overridePendingTransition(0, 0) }
        if (!revealed || animsOff()) { super.finish(); return }
        closing = true
        veil.animate().alpha(0f).setDuration(110).start()
        column.animate().alpha(0f).setDuration(110).start()
        glow.animate().alpha(0f).setDuration(110).start()
        main.postDelayed({ super.finish() }, 120)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.getBooleanExtra(EXTRA_WAKE, false) && revealed) buzz("confirm")
        if (!busy && micState == MicState.TALK && Alarms.token(this).isNotEmpty() && revealed) listen() // pressed again or said the wake word again: listen again
    }

    private fun listen() {
        if (Alarms.token(this).isEmpty()) { status(getString(R.string.voice_connect_first)); return }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 31)
            return
        }
        readAnimsOff()
        stopSpeaking()
        rec?.destroy()
        if (attempt < 0) attempt = Speech.good(this).coerceIn(0, Speech.count(this) - 1)
        ready = false
        val r = Speech.make(this, attempt)
        rec = r
        // Never answers: try the next speech service.
        main.postDelayed({ if (rec === r && !ready && attempt + 1 < Speech.count(this)) { attempt++; listen() } }, 2500)
        status(getString(R.string.voice_listening))
        micState = MicState.LISTENING
        glow.idle = 0.15f
        glow.listening = true
        r.setRecognitionListener(object : RecognitionListener {
            override fun onPartialResults(b: Bundle?) { text(b)?.let { heardText = it } } // silent: no announcement for partial words
            override fun onResults(b: Bundle?) {
                glow.listening = false
                retries = 0
                val t = text(b)
                val cb = awaiting
                if (t.isNullOrBlank()) { status(getString(R.string.voice_not_caught)); if (cb != null) { awaiting = null; cb(null) }; micState = MicState.TALK; return }
                micState = MicState.THINKING // stays so until the answer is in (ask) or the question's reply is taken
                heardText = t
                buzz("click") // heard and sent
                Speech.remember(this@AssistActivity, attempt)
                if (cb != null) { awaiting = null; micState = MicState.TALK; heard.announceForAccessibility(t); cb(t); return } // an answer to a question the assistant asked
                ask(t)
            }
            override fun onError(error: Int) {
                micState = MicState.TALK
                glow.listening = false
                // The on-device recognizer failed: try the phone's normal speech service once.
                if ((!ready || Speech.tryNext(error)) && attempt + 1 < Speech.count(this@AssistActivity)) { attempt++; main.postDelayed({ listen() }, 300); return }
                // The phone's recognizer was still letting go of the wake word: try once more.
                if ((error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY || error == SpeechRecognizer.ERROR_CLIENT) && retries++ < 2) {
                    main.postDelayed({ listen() }, 600); return
                }
                val notHeard = error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT
                status(if (notHeard) getString(R.string.voice_not_heard) else getString(R.string.voice_cannot_listen, Speech.why(error)))
                if (!notHeard) buzz("reject")
                awaiting?.let { awaiting = null; it(null) }
            }
            override fun onReadyForSpeech(p: Bundle?) {
                ready = true
                glow.burst() // the mic is open: flare
                buzz("tick") // and a light tap: speak now
                if (!startSounded) { startSounded = true; Sfx.play(this@AssistActivity, "live_start") } // the cue means "speak now"; once per screen
            }
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) { glow.feed(rmsdB) }
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() { micState = MicState.THINKING; glow.level = 0f; glow.listening = false }
            override fun onEvent(eventType: Int, params: Bundle?) {}
            private fun text(b: Bundle?) = b?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.trim()
        })
        r.startListening(Speech.intent(this, true))
    }

    @Deprecated("Deprecated in Java")
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) listen() else status(getString(R.string.voice_mic_off))
    }

    /** Send what was said to the "Voice" chat and wait for the answer. */
    private fun ask(text: String) {
        busy = true
        spokenByTalkBack = false
        heardText = text
        answerText = getString(R.string.voice_thinking)
        // One announcement for the words and the wait, so the second never cuts the first.
        heard.announceForAccessibility(getString(R.string.voice_heard_thinking, text, getString(R.string.voice_thinking)))
        micState = MicState.THINKING
        outcome = "confirm"
        io.execute {
            val (reply, listenAfter) = try { send(text) } catch (e: Exception) { failed(getString(R.string.voice_went_wrong)) }
            main.post {
                busy = false
                micState = MicState.TALK
                answerText = reply
                buzz(outcome)
                speak(reply, listenAfter)
                // The app's voice is silent when media volume is 0: then TalkBack reads the answer instead.
                if (getSystemService(android.media.AudioManager::class.java)?.getStreamVolume(android.media.AudioManager.STREAM_MUSIC) == 0) { spokenByTalkBack = true; answer.announceForAccessibility(reply) }
            }
        }
    }

    private var player: android.media.MediaPlayer? = null
    private var visualizer: android.media.audiofx.Visualizer? = null
    /** Remember that the server has no voice, so the next answers do not wait for it. */
    private var serverVoice = true

    /**
     * Read something out with the Kokoro voice on your server, and light the glow with the voice as it
     * plays. If the server has no voice, the phone's own is used. With `listenAfter`, the microphone
     * opens when the words end (live mode).
     */
    private fun speak(text: String, listenAfter: Boolean) {
        Sfx.stopLoop() // the thinking loop never overlaps the spoken answer
        stopSpeaking()
        if (!speechOn) { if (listenAfter && !isFinishing) listen(); return }
        val clean = text.replace(Regex("[*_#`>]"), "").take(1500)
        if (!serverVoice) { phoneVoice(clean, listenAfter); return }
        net.execute {
            val (code, wav) = Alarms.httpBytes(this, "POST", "/v1/speech", JSONObject().put("text", clean).toString())
            main.post {
                if (isFinishing || isDestroyed) return@post
                if (code == 200 && wav.size > 64) play(wav, listenAfter)
                else {
                    if (code == 503 || code == 404) serverVoice = false // no voice on this server
                    phoneVoice(clean, listenAfter)
                }
            }
        }
    }

    /** Set when TalkBack was already given the answer, so a failed voice does not say it twice. */
    private var spokenByTalkBack = false

    private fun phoneVoice(text: String, listenAfter: Boolean) {
        speaking = true
        val ok = tts?.speak(text, TextToSpeech.QUEUE_FLUSH, null, if (listenAfter) LISTEN_AFTER else "answer") == TextToSpeech.SUCCESS
        // Neither voice could speak: TalkBack reads the answer, once.
        if (!ok) { speaking = false; if (!spokenByTalkBack) answer.announceForAccessibility(text) }
    }

    private fun play(wav: ByteArray, listenAfter: Boolean) {
        try {
            val f = java.io.File(cacheDir, "say.wav")
            f.writeBytes(wav)
            val mp = android.media.MediaPlayer()
            mp.setAudioAttributes(android.media.AudioAttributes.Builder()
                .setUsage(android.media.AudioAttributes.USAGE_ASSISTANT).setContentType(android.media.AudioAttributes.CONTENT_TYPE_SPEECH).build())
            mp.setDataSource(f.path)
            mp.setOnCompletionListener {
                speaking = false
                glow.level = 0f
                stopSpeaking()
                if (listenAfter && !isFinishing) listen()
            }
            mp.setOnErrorListener { _, _, _ -> speaking = false; stopSpeaking(); if (listenAfter && !isFinishing) listen(); true }
            mp.prepare()
            player = mp
            // The glow follows the assistant's voice while it talks.
            try {
                val v = android.media.audiofx.Visualizer(mp.audioSessionId)
                v.captureSize = android.media.audiofx.Visualizer.getCaptureSizeRange()[0].coerceAtLeast(256)
                v.setDataCaptureListener(object : android.media.audiofx.Visualizer.OnDataCaptureListener {
                    override fun onWaveFormDataCapture(vis: android.media.audiofx.Visualizer?, w: ByteArray?, rate: Int) {
                        if (w == null) return
                        var sum = 0.0
                        for (b in w) { val d = ((b.toInt() and 0xFF) - 128) / 128.0; sum += d * d }
                        glow.level = (Math.sqrt(sum / w.size) * 4.0).toFloat().coerceIn(0f, 1f)
                    }
                    override fun onFftDataCapture(vis: android.media.audiofx.Visualizer?, fft: ByteArray?, rate: Int) {}
                }, android.media.audiofx.Visualizer.getMaxCaptureRate() / 2, true, false)
                v.enabled = true
                visualizer = v
            } catch (e: Exception) { /* no visualizer on this phone: the glow just breathes */ }
            speaking = true
            mp.start()
        } catch (e: Exception) {
            speaking = false
            stopSpeaking()
            if (listenAfter && !isFinishing) listen()
        }
    }

    private fun stopSpeaking() {
        speaking = false
        try { visualizer?.enabled = false; visualizer?.release() } catch (e: Exception) {}
        visualizer = null
        try { player?.release() } catch (e: Exception) {}
        player = null
        tts?.stop()
    }

    /**
     * Send what was said as live speech (the server tells the model it is being spoken to). Returns the
     * answer and whether the assistant asked for the microphone to open for a reply.
     */
    private fun send(text: String): Pair<String, Boolean> {
        val prefs = getSharedPreferences("app", MODE_PRIVATE)
        var thread = prefs.getString("voice_thread", null)
        val msgId = java.util.UUID.randomUUID().toString() // a repeat of the same message is the same turn on the server
        /** A call that did not get through (network, a busy server) is tried again, up to three times. */
        fun call(method: String, path: String, body: String? = null): Pair<Int, String> {
            var r = Alarms.http(this, method, path, body)
            var n = 0
            while ((r.first == -1 || r.first == 429 || r.first in 502..504) && n < 3) { Thread.sleep(if (n == 0) 1200L else 3000L); r = Alarms.http(this, method, path, body); n++ }
            return r
        }
        fun post(): Pair<Int, String> = call("POST", "/v1/threads/$thread/messages", JSONObject().put("text", text).put("live", true).put("interrupt", true).put("client_msg_id", msgId).toString())
        var r = if (thread != null) post() else 404 to ""
        // First time, the chat was deleted (404), or it was archived from the chat list (409): start a new one.
        if (r.first == 404 || r.first == 409) {
            val (c, b) = call("POST", "/v1/threads", JSONObject().put("title", "Voice").toString())
            if (c != 201) return failed(if (c == -1) getString(R.string.voice_no_server) else getString(R.string.voice_server_answered, c))
            thread = JSONObject(b).getString("id")
            prefs.edit().putString("voice_thread", thread).apply()
            r = post()
        }
        if (r.first == -1) return failed(getString(R.string.voice_no_server))
        if (r.first != 202) return failed(getString(R.string.voice_server_answered, r.first))
        val turn = JSONObject(r.second).optString("turn_id")
        val until = System.currentTimeMillis() + 300_000 // a cold local model can take a while to load
        var listen = false
        var tries = 0
        var lost = 0
        var finished = false
        var polled = 0L
        while (System.currentTimeMillis() < until) {
            Thread.sleep(800)
            // A phone action of this turn (a screenshot, a timer) is fetched quickly even without the event stream.
            if (!NoticeStream.connected && android.os.SystemClock.uptimeMillis() - polled >= 2000) {
                polled = android.os.SystemClock.uptimeMillis()
                PhoneActions.pollAsync(this)
            }
            val (c, b) = Alarms.http(this, "GET", "/v1/turns/$turn")
            if (c != 200) { if (++lost > 25) return failed(getString(R.string.voice_lost)); continue }
            lost = 0
            val t = JSONObject(b)
            when (t.optString("status")) {
                "done", "error", "cancelled" -> {
                    listen = t.optBoolean("listen"); finished = true
                    // The model could not be reached: say it plainly (the server has the reason).
                    if (t.optString("status") == "error") { val m = t.optJSONObject("error")?.optString("message").orEmpty(); if (m.isNotBlank() && m != "null") return failed(m) }
                    break
                }
                "waiting" -> {
                    // Waiting for a yes or an answer: ask out loud and listen, unless it must be a tap.
                    val a = pendingFor(turn) ?: continue
                    if (!a.optBoolean("voice_ok")) { outcome = "attention"; return getString(R.string.voice_needs_tap) to false }
                    if (++tries > 4) return failed(getString(R.string.voice_no_answer))
                    if (!askAloud(a)) return failed(getString(R.string.voice_no_answer_heard))
                }
            }
        }
        if (!finished) return failed(getString(R.string.voice_too_slow))
        // The newest page holds the newest messages: follow the cursor to the end.
        var cursor = ""
        var answer = ""
        while (true) {
            val (c, b) = Alarms.http(this, "GET", "/v1/threads/$thread/messages?limit=200" + (if (cursor.isEmpty()) "" else "&cursor=$cursor"))
            if (c != 200) return failed(getString(R.string.voice_server_answered, c))
            val page = JSONObject(b)
            val items = page.optJSONArray("items") ?: break
            for (i in 0 until items.length()) {
                val m = items.getJSONObject(i)
                if (m.optString("role") == "assistant" && m.optString("turn_id") == turn) {
                    val t = m.optJSONObject("body")?.optString("content").orEmpty()
                    if (t.isNotBlank() && t != "null") answer = t
                }
            }
            cursor = page.optString("next_cursor", "")
            if (cursor.isEmpty() || cursor == "null") break
        }
        return (if (answer.isNotEmpty()) answer else getString(R.string.voice_no_answer_yet)) to (listen && answer.isNotEmpty())
    }

    /** The approval this turn is waiting on, if any. */
    private fun pendingFor(turn: String): JSONObject? {
        val (c, b) = Alarms.http(this, "GET", "/v1/approvals?status=pending&limit=50")
        if (c != 200) return null
        val items = JSONObject(b).optJSONArray("items") ?: return null
        for (i in 0 until items.length()) { val a = items.getJSONObject(i); if (a.optString("turn_id") == turn) return a }
        return null
    }

    /** Read the question out, open the microphone, and send the spoken answer. False if nothing was heard. */
    private fun askAloud(a: JSONObject): Boolean {
        val isQuestion = a.optString("kind") == "question"
        val q = a.optString("question")
        for (round in 0 until 2) {
            val got = java.util.concurrent.SynchronousQueue<String>()
            val none = "__no_answer__"
            main.post {
                answerText = q
                buzz("attention") // the assistant needs a yes, a no or an answer
                heardText = if (isQuestion) getString(R.string.voice_listening) else getString(R.string.voice_say_yes_no)
                awaiting = { t -> Thread { try { got.offer(t ?: none, 5, java.util.concurrent.TimeUnit.SECONDS) } catch (e: Exception) {} }.start() }
                speak(if (round == 0) q else getString(R.string.voice_please_yes_no), true)
            }
            val said = got.poll(90, java.util.concurrent.TimeUnit.SECONDS)
            if (said == null || said == none) { main.post { awaiting = null }; return false }
            val body = JSONObject().put("via", "voice")
            if (isQuestion) body.put("answer", "reply").put("text", said)
            else when (yesNo(said)) {
                true -> body.put("answer", "yes")
                false -> body.put("answer", "no")
                null -> continue // not a clear answer: ask once more
            }
            val (c, _) = Alarms.http(this, "POST", "/v1/approvals/" + a.optString("id"), body.toString())
            return c == 200 || c == 409 // 409: it was answered on the screen meanwhile
        }
        return false
    }

    /** True for a clear yes, false for a clear no, null for anything else. A no always wins. */
    private fun yesNo(said: String): Boolean? {
        val w = said.lowercase(Locale.ROOT).replace(Regex("[^a-z' ]"), " ").trim().split(Regex("\\s+")).toSet()
        val no = setOf("no", "nope", "don't", "dont", "cancel", "stop", "deny", "never", "negative")
        val yes = setOf("yes", "yeah", "yep", "yup", "sure", "ok", "okay", "approve", "confirm", "go", "do", "correct")
        if (w.any { it in no } || said.lowercase(Locale.ROOT).contains("do not")) return false
        if (w.any { it in yes }) return true
        return null
    }

    override fun onDestroy() {
        Sfx.onFocusLost = null
        Sfx.stopLoop()
        stopBeat()
        ScreenShot.dropCard(shotCard)
        pulse?.cancel()
        revealAnim?.cancel()
        stopSpeaking()
        rec?.destroy()
        tts?.shutdown()
        io.shutdownNow()
        net.shutdownNow()
        WakeService.pauseFor(this, false)
        super.onDestroy()
    }

    companion object {
        /** Utterance id: when these words end, open the microphone. */
        private const val LISTEN_AFTER = "listen_after"
        /** Set by WakeService: the card was opened by the wake word. */
        const val EXTRA_WAKE = "from_wake"
        private const val BEAT_MS = 1400L
        private const val BEAT_MAX_MS = 45_000L
    }
}