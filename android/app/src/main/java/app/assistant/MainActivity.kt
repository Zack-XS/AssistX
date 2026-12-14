package app.assistant

import android.Manifest
import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.util.Log
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import org.json.JSONArray
import org.json.JSONObject

/**
 * Hosts the app's screens (the web page in assets/index.html) in a full-screen WebView and gives
 * it native things: the server address and token kept in the Keystore, microphone permission,
 * dictation, always-on listening (CaptureService), vibration, dialogs, and the Back button.
 */
class MainActivity : ComponentActivity() {
    private lateinit var web: WebView
    private lateinit var prefs: SharedPreferences
    private lateinit var root: FrameLayout
    private var dictation: SpeechRecognizer? = null
    private var wantDictation = false
    private var wantCapture = false
    private var tried = 0L
    @Volatile private var resumed = false
    // The page says it started (NativeApp.pageReady). If it does not, a bad update broke it: the app
    // offers its own way out (update, reload) that does not need the page.
    @Volatile private var pageOk = false
    /** A tapped notification asked for this chat; opened once the page is ready. */
    private var pendingThread: String? = null

    private fun openPendingThread() {
        val t = pendingThread ?: return
        pendingThread = null
        // Only a plain chat id reaches the page.
        val id = Safety.chatId(t) ?: return
        // The page may still be connecting: try for a few seconds.
        js("(function(t){var n=0;(function go(){if(window.openThread&&typeof cfg!=='undefined'&&cfg.tok){openThread(t)}else if(n++<20){setTimeout(go,300)}})()})(${JSONObject.quote(id)})")
    }

    /** A home-screen shortcut asked for a screen (calendar, alarms, new-event, new-alarm); opened once the page is connected. */
    private var pendingOpen: String? = null

    private fun openPendingView() {
        val v = pendingOpen ?: return
        pendingOpen = null
        if (v !in OPEN_VIEWS) return
        js("(function(v){var n=0;(function go(){if(window.__open&&window.__ready){__open(v)}else if(n++<30){setTimeout(go,300)}})()})(${JSONObject.quote(v)})")
    }
    private var lastJsError = ""
    private var rescueShown = false
    private var rescueScheduled = false
    private var forceInstall = false
    @Volatile private var oauthLink = ""
    private var barPx = intArrayOf(0, 0, 0, 0)

    /** Tell the page how big the bars are (top, right, bottom, left) in CSS pixels. */
    private fun pushInsets() {
        val d = resources.displayMetrics.density
        val (t, r, b, l) = barPx.map { it / d }
        web.evaluateJavascript(
            "(function(s){s.setProperty('--sat','${t}px');s.setProperty('--sar','${r}px');s.setProperty('--sab','${b}px');s.setProperty('--sal','${l}px')})(document.documentElement.style)", null)
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = getSharedPreferences("app", MODE_PRIVATE)
        takeDebugExtras(intent)
        takeLink(intent)
        takeShare(intent)
        PhoneActions.askContacts = { runOnUiThread { if (resumed) requestPermissions(arrayOf(Manifest.permission.READ_CONTACTS), REQ_SETUP) } }
        GoogleHome.attach(this)
        pendingThread = intent?.getStringExtra(EXTRA_THREAD)
        pendingOpen = intent?.getStringExtra(EXTRA_OPEN)

        // Full screen: draw under the status bar, the navigation bar and the camera cutout.
        window.setDecorFitsSystemWindows(false)
        window.attributes = window.attributes.also { it.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS }

        root = FrameLayout(this)
        web = WebView(this)
        // No white frame in dark mode before the first paint.
        web.setBackgroundColor(getColor(if (appDark()) R.color.dark_page else R.color.light_page))
        root.addView(web, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        setContentView(root)
        // Keep the page clear of the camera cutout, the keyboard, and the bars when they are showing.
        root.setOnApplyWindowInsetsListener { v, insets ->
            // Keep room for the bars and the camera cutout even while they are hidden, so the page
            // never touches the top or bottom edge. The keyboard pushes the page up.
            val bars = insets.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            val kb = insets.getInsets(WindowInsets.Type.ime()).bottom
            // The page draws under the bars (so a theme change covers them too) and gets their size
            // as CSS values. Only the keyboard is still handled here, by padding.
            val kbUp = kb > bars.bottom
            barPx = intArrayOf(bars.top, bars.right, if (kbUp) 0 else bars.bottom, bars.left)
            v.setPadding(0, 0, 0, if (kbUp) kb else 0)
            pushInsets()
            WindowInsets.CONSUMED
        }
        setBars(appDark())

        web.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            // The page is served from https://appassets.androidplatform.net and talks to your own
            // server over plain http, so mixed content has to be allowed.
            mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            allowFileAccess = false
            allowContentAccess = false
            setSupportZoom(false)
            setSupportMultipleWindows(false)
            textZoom = (resources.configuration.fontScale * 100).toInt().coerceIn(85, 200) // the phone's text size reaches the page
        }
        web.overScrollMode = android.view.View.OVER_SCROLL_NEVER
        web.isHapticFeedbackEnabled = false // no stray system buzz on a long press
        // Back at target SDK 36 goes through a callback; onBackPressed is no longer called there.
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, android.window.OnBackInvokedCallback { back() })
        web.addJavascriptInterface(Bridge(), "NativeApp")
        web.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                val u = request.url
                if (u.scheme != "https" || u.host != HOST) return null
                val path = u.path.orEmpty()
                if (path != "/" && path != "/index.html") {
                    return WebResourceResponse("text/plain", "utf-8", 404, "Not found", emptyMap(), "".byteInputStream())
                }
                return WebResourceResponse("text/html", "utf-8", 200, "OK", mapOf("Cache-Control" to "no-store", "Content-Security-Policy" to pageCsp), page.byteInputStream())
            }

            override fun onPageStarted(view: WebView, url: String, favicon: android.graphics.Bitmap?) {
                pushInsets() // the page lays out with real bar sizes from its first frame
            }

            override fun onPageFinished(view: WebView, url: String) {
                pushInsets()
                if (!rescueScheduled) { rescueScheduled = true; web.postDelayed({ if (!pageOk) showRescue() }, 8000) }
            }

            // The page never leaves its own address; links go to the phone's browser. Only normal web links,
            // never file, content or app schemes from a tapped link.
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val raw = request.url
                if (raw.scheme == "https" && raw.host == HOST) return false
                val u = Safety.webUrl(raw.toString())
                if (u == null) {
                    Log.w("Safety", "blocked a page link")
                    return true
                }
                startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(u)))
                return true
            }
        }
        web.webChromeClient = object : WebChromeClient() {
            override fun onShowFileChooser(view: WebView, callback: android.webkit.ValueCallback<Array<android.net.Uri>>, params: FileChooserParams): Boolean {
                pick?.onReceiveValue(null)
                pick = callback
                return try { startActivityForResult(params.createIntent(), REQ_FILE); true } catch (e: Exception) { pick = null; false }
            }

            override fun onConsoleMessage(m: android.webkit.ConsoleMessage): Boolean {
                if (m.messageLevel() == android.webkit.ConsoleMessage.MessageLevel.ERROR) lastJsError = "${m.message()} (line ${m.lineNumber()})"
                return false
            }

            override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult): Boolean {
                dlg().setMessage(message)
                    .setPositiveButton(android.R.string.ok) { _, _ -> result.confirm() }.setOnCancelListener { result.cancel() }.show()
                return true
            }

            override fun onJsConfirm(view: WebView, url: String, message: String, result: JsResult): Boolean {
                dlg().setMessage(message)
                    .setPositiveButton(android.R.string.ok) { _, _ -> result.confirm() }
                    .setNegativeButton(android.R.string.cancel) { _, _ -> result.cancel() }.setOnCancelListener { result.cancel() }.show()
                return true
            }

            override fun onJsPrompt(view: WebView, url: String, message: String, defaultValue: String?, result: JsPromptResult): Boolean {
                val pad = (24 * resources.displayMetrics.density).toInt()
                val input = EditText(this@MainActivity).apply { setText(defaultValue.orEmpty()); setSingleLine(); requestFocus() }
                val box = FrameLayout(this@MainActivity).apply { setPadding(pad, pad / 2, pad, 0); addView(input) }
                dlg().setMessage(message).setView(box)
                    .setPositiveButton(android.R.string.ok) { _, _ -> result.confirm(input.text.toString()) }
                    .setNegativeButton(android.R.string.cancel) { _, _ -> result.cancel() }.setOnCancelListener { result.cancel() }.show()
                return true
            }
        }
        CaptureService.listener = { runOnUiThread { js("window.__captureChanged&&__captureChanged()") } }
        Updater.listener = {
            runOnUiThread {
                js("window.__updateChanged&&__updateChanged()")
                // Ready and switched on: install now, once per version, while the app is open.
                if (Updater.state == Updater.State.READY && (forceInstall || prefs.getBoolean("auto_update", true)) && tried != Updater.latestCode && resumed) {
                    tried = Updater.latestCode
                    Updater.install(this)
                }
            }
        }
        web.loadUrl("https://$HOST/index.html")
        Sfx.warm(this)
        web.postDelayed({ Updater.check(this, true) }, 4000)
        Alarms.ensurePeriodic(this)
        Alarms.syncAsync(this)
        LocationService.listener = { runOnUiThread { js("window.__locationChanged&&__locationChanged()") } }
        WakeService.listener = { runOnUiThread { js("window.__voiceChanged&&__voiceChanged()") } }
        // The wake word comes back when the app opens (Android does not let a microphone service start from the background).
        if (prefs.getBoolean(WakeService.KEY_ON, false) && hasMic() && !WakeService.active) try { startForegroundService(Intent(this, WakeService::class.java)) } catch (e: Exception) { }
        HealthSync.listener = { runOnUiThread { js("window.__healthChanged&&__healthChanged()") } }
        CalendarSync.listener = { j -> runOnUiThread { js("window.__calendarChanged&&window.__calendarChanged(${JSONObject.quote(j)})") } }
        // The app is on screen, so it may start even without "Allow all the time".
        if (prefs.getBoolean(LocationService.KEY_ON, false) && LocationService.allowed(this) && !LocationService.active) startLocation()
    }

    // ---------- file picker (for uploading an alarm sound) ----------

    private var pick: android.webkit.ValueCallback<Array<android.net.Uri>>? = null

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_CAMERA) { val u = shotUri; if (resultCode == RESULT_OK && u != null) readPhotoUri(u, false) { java.io.File(cacheDir, "photos/shot.jpg").delete() }; return }
        if (requestCode == REQ_PHOTO) { data?.data?.takeIf { resultCode == RESULT_OK }?.let { readPhotoUri(it, false) {} }; return }
        if (requestCode == REQ_HEALTH) { finishHealth(); return }
        if (requestCode == REQ_SPEECH) {
            // The phone's own speech window (last resort). Send what it heard to the page.
            val t = data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()?.takeIf { it.isNotBlank() }
            if (resultCode == RESULT_OK && t != null) js("window.__dictation&&__dictation(${JSONObject.quote(t)},false)")
            return
        }
        if (requestCode != REQ_FILE) return
        pick?.onReceiveValue(WebChromeClient.FileChooserParams.parseResult(resultCode, data))
        pick = null
    }

    /** What the alarm page needs to know: can alarms be exact, light up the screen, and show at all. */
    private fun alarmStatus(): String {
        val am = getSystemService(android.app.AlarmManager::class.java)
        val nm = getSystemService(android.app.NotificationManager::class.java)
        val full = if (Build.VERSION.SDK_INT >= 34) nm.canUseFullScreenIntent() else true
        return JSONObject().put("exact", am.canScheduleExactAlarms()).put("fullscreen", full).put("notifications", nm.areNotificationsEnabled()).toString()
    }

    private fun openAlarmSettings(kind: String) {
        val uri = android.net.Uri.parse("package:$packageName")
        val i = when (kind) {
            "exact" -> Intent(android.provider.Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, uri)
            "fullscreen" -> if (Build.VERSION.SDK_INT >= 34) Intent(android.provider.Settings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT, uri) else null
            "notifications" -> if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_MIC); null
            } else Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, packageName)
            else -> null
        } ?: return
        try { startActivity(i) } catch (e: Exception) { startActivity(Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, uri)) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.getStringExtra(EXTRA_THREAD)?.let { pendingThread = it; if (pageOk) openPendingThread() }
        intent.getStringExtra(EXTRA_OPEN)?.let { pendingOpen = it; if (pageOk) openPendingView() }
        if (intent.action == PlaceWatch.ACTION_START) setCapture(true)
        if (takeDebugExtras(intent)) web.loadUrl("https://$HOST/index.html")
        if (takeLink(intent)) js("window.__oauthCheck&&__oauthCheck()")
        takeShare(intent)
    }

    /** The sign-in page sends the browser back to app.assistant://...; keep what it sent for the page to pick up. */
    private fun takeLink(i: Intent?): Boolean {
        val d = i?.data ?: return false
        if (d.scheme != "app.assistant") return false
        oauthLink = JSONObject().put("code", d.getQueryParameter("code") ?: "").put("state", d.getQueryParameter("state") ?: "").put("error", d.getQueryParameter("error") ?: "").toString()
        return true
    }

    // ---------- shared from other apps, and photos read on the phone ----------

    /** Something shared to the app (the share sheet): (kind, text), handed to the page once it is ready. */
    private var pendingShare: Pair<String, String>? = null
    private var shotUri: android.net.Uri? = null

    private fun takeShare(i: Intent?) {
        if (i?.action != Intent.ACTION_SEND) return
        val type = i.type ?: return
        if (type.startsWith("image/")) {
            @Suppress("DEPRECATION")
            val uri = (if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(Intent.EXTRA_STREAM, android.net.Uri::class.java) else i.getParcelableExtra(Intent.EXTRA_STREAM) as? android.net.Uri) ?: return
            readPhotoUri(uri, true) {}
        } else {
            val t = listOfNotNull(i.getStringExtra(Intent.EXTRA_SUBJECT), i.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()).joinToString("\n").trim()
            if (t.isEmpty()) return
            pendingShare = "text" to t.take(20000)
            if (pageOk) deliverShare()
        }
    }

    /** A shared photo: the picture (base64 JPEG, or null when it could not be made), the text read in it, its name. */
    private class SharedPhoto(val data: String?, val text: String?, val name: String)
    private var pendingPhoto: SharedPhoto? = null

    private fun deliverShare() {
        pendingPhoto?.let { p -> pendingPhoto = null; deliverPhoto(p) }
        val s = pendingShare ?: return
        pendingShare = null
        js("(function(k,t){var n=0;(function go(){if(window.__shared&&typeof cfg!=='undefined'&&cfg.tok){__shared(k,t)}else if(n++<30){setTimeout(go,300)}})()})(${JSONObject.quote(s.first)},${JSONObject.quote(s.second)})")
    }

    /**
     * Read the text in a photo here on the phone. A photo from the camera button sends only the text. A photo shared
     * to the app also goes as a small JPEG when the page can take pictures (`window.__sharedImage`), else as text.
     */
    private fun readPhotoUri(uri: android.net.Uri, shared: Boolean, after: () -> Unit) {
        android.widget.Toast.makeText(this, getString(R.string.photo_reading), android.widget.Toast.LENGTH_SHORT).show()
        PhotoText.read(this, uri) { t ->
            if (shared) {
                Thread {
                    val data = SharedImage.encode(this, uri)
                    val name = SharedImage.name(this, uri)
                    runOnUiThread {
                        after()
                        if (data == null && t == null) { info(R.string.err_photo); return@runOnUiThread }
                        pendingPhoto = SharedPhoto(data, t?.take(20000), name)
                        if (pageOk) deliverShare()
                    }
                }.start()
                return@read
            }
            after()
            if (t == null) info(R.string.err_photo) else js("window.__photoText&&__photoText(${JSONObject.quote(t.take(20000))})")
        }
    }

    /** The picture when the page has `__sharedImage(json)`, else the old `__shared("photo", text)`. */
    private fun deliverPhoto(p: SharedPhoto) {
        val text = p.text
        if (p.data == null) {
            if (text != null) { pendingShare = "photo" to text; deliverShare() } else info(R.string.err_photo)
            return
        }
        web.evaluateJavascript("typeof window.__sharedImage === 'function'") { r ->
            if (r == "true") {
                val json = JSONObject().put("data", p.data).put("mime", "image/jpeg").put("text", text.orEmpty()).put("name", p.name).toString()
                // One JSON text argument, quoted; the page parses it. Waits for the sign-in like __shared.
                js("(function(j){var n=0;(function go(){if(typeof window.__sharedImage==='function'&&typeof cfg!=='undefined'&&cfg.tok){window.__sharedImage(j)}else if(n++<30){setTimeout(go,300)}})()})(${JSONObject.quote(json)})")
                Log.i(TAG, "shared photo handed to the page as a picture")
            } else if (text != null) {
                pendingShare = "photo" to text
                deliverShare()
            } else {
                info(R.string.err_photo)
            }
        }
    }

    /** The camera button: take a photo or pick one. */
    private fun choosePhoto() {
        dlg().setTitle(R.string.photo_title)
            .setItems(arrayOf(getString(R.string.photo_take), getString(R.string.photo_choose))) { _, which ->
                try {
                    if (which == 0) {
                        val f = java.io.File(java.io.File(cacheDir, "photos").apply { mkdirs() }, "shot.jpg")
                        val u = androidx.core.content.FileProvider.getUriForFile(this, "$packageName.photos", f)
                        shotUri = u
                        startActivityForResult(Intent(android.provider.MediaStore.ACTION_IMAGE_CAPTURE).putExtra(android.provider.MediaStore.EXTRA_OUTPUT, u)
                            .addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION), REQ_CAMERA)
                    } else {
                        val i = if (Build.VERSION.SDK_INT >= 33) Intent(android.provider.MediaStore.ACTION_PICK_IMAGES)
                            else Intent(Intent.ACTION_GET_CONTENT).setType("image/*").addCategory(Intent.CATEGORY_OPENABLE)
                        startActivityForResult(i, REQ_PHOTO)
                    }
                } catch (e: Exception) { info(R.string.err_no_camera) }
            }.setNegativeButton(android.R.string.cancel, null).show()
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        Notices.pageOnScreen = true
        js("window.__setupChanged&&__setupChanged()") // back from a system screen: refresh the checklist
        if (System.currentTimeMillis() - Updater.lastCheck > 30 * 60 * 1000) Updater.check(this, true)
        Alarms.syncAsync(this)
        HealthSync.syncSoon(this)
        CalendarSync.syncAsync(this) // sends only when the phone's calendars changed or 6 hours passed
        PhoneActions.pollAsync(this)
        Thread { NotifyListener.refresh(this) }.start()
    }

    override fun onPause() {
        resumed = false
        Notices.pageOnScreen = false
        LanScan.cancel() // a server scan is for the screen in front of the user
        super.onPause()
    }

    /** The phone's text size, language or dark mode changed: the page follows without a reload. */
    override fun onConfigurationChanged(c: Configuration) {
        super.onConfigurationChanged(c)
        web.settings.textZoom = (c.fontScale * 100).toInt().coerceIn(85, 200)
        setBars(appDark()) // keep the page's own theme, not the phone's
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= TRIM_MEMORY_UI_HIDDEN) Sfx.release()
    }

    override fun onDestroy() {
        CaptureService.listener = null
        CalendarSync.listener = null
        PhoneActions.askContacts = null
        Updater.listener = null
        LanScan.cancel(report = false)
        dictation?.destroy()
        web.destroy()
        super.onDestroy()
    }

    // ---------- look ----------

    /** A plain native message with an OK button, for things the page cannot do (instead of the page's alert()). */
    private fun info(msg: Int) { if (!isFinishing) dlg().setTitle(R.string.app_name).setMessage(msg).setPositiveButton(android.R.string.ok, null).show() }

    /** A dialog in the app's own light or dark, not the phone's. */
    private fun dlg() = AlertDialog.Builder(this, if (appDark()) android.R.style.Theme_DeviceDefault_Dialog_Alert else android.R.style.Theme_DeviceDefault_Light_Dialog_Alert)

    /** The app's own theme (set by the page), else the phone's. */
    private fun appDark(): Boolean = when (prefs.getInt("theme_dark", -1)) { 0 -> false; 1 -> true; else -> isNight() }

    // The status and navigation bars stay visible (clock, battery, signal); the page draws under them.

    private fun isNight() = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

    /** Window colour behind the page and dark or light system bar icons (for when the bars show). */
    private fun setBars(dark: Boolean) {
        window.decorView.setBackgroundColor(getColor(if (dark) R.color.dark_page else R.color.light_page))
        val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else mask, mask)
    }

    // ---------- back ----------

    @android.annotation.SuppressLint("GestureBackNavigation") // the callback in onCreate covers Android 13+
    @Deprecated("Android 12 only: later versions use the callback registered in onCreate.")
    override fun onBackPressed() = back()

    /** Back is handled by the page (`window.__back()`: tour, chat menu, sign-in step, sub page, tab). The app leaves only on "exit". */
    private fun back() {
        web.evaluateJavascript("(function(){try{return typeof window.__back==='function'?String(window.__back()):'exit'}catch(e){return 'exit'}})()") { r ->
            if (r == null || r.contains("exit")) finish()
        }
    }

    private fun js(code: String) = web.evaluateJavascript(code, null)

    /** The page did not start. Offer an update (the fix is usually a newer version) or a reload. */
    private fun showRescue() {
        if (rescueShown || isFinishing) return
        rescueShown = true
        val why = if (lastJsError.isEmpty()) "" else getString(R.string.rescue_error, lastJsError)
        dlg()
            .setTitle(R.string.rescue_title)
            .setMessage(getString(R.string.rescue_message, why))
            .setPositiveButton(R.string.rescue_update) { _, _ ->
                forceInstall = true; tried = 0L; rescueShown = false
                android.widget.Toast.makeText(this, getString(R.string.rescue_looking), android.widget.Toast.LENGTH_SHORT).show()
                if (Updater.state == Updater.State.READY) Updater.install(this) else Updater.check(this, false)
                web.postDelayed({ if (!pageOk && Updater.state != Updater.State.DOWNLOADING && Updater.state != Updater.State.READY && Updater.state != Updater.State.INSTALLING) showRescue() }, 15000)
            }
            .setNeutralButton(R.string.dlg_reload) { _, _ -> rescueShown = false; lastJsError = ""; web.reload() }
            .setNegativeButton(R.string.dlg_close, null)
            .show()
    }

    // ---------- microphone ----------

    private fun hasMic() = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    /** Alarms and reminders need to show. Ask once, also for installs that were asked about the mic long ago. */
    private fun askForNotificationsOnce() {
        if (Build.VERSION.SDK_INT < 33 || prefs.getBoolean("asked_notifications", false)) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        prefs.edit().putBoolean("asked_notifications", true).apply()
        dlg()
            .setTitle(R.string.notif_title)
            .setMessage(R.string.notif_message)
            .setPositiveButton(R.string.dlg_continue) { _, _ -> requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_MIC) }
            .setNegativeButton(R.string.dlg_not_now, null)
            .show()
    }

    /** First launch: say why, then ask. The system asks again later if it is ever needed and was refused. */
    private fun askForMicrophoneOnce() {
        if (prefs.getBoolean("asked_mic", false)) { askForNotificationsOnce(); return }
        prefs.edit().putBoolean("asked_mic", true).apply()
        if (hasMic()) {
            // The mic came first: alarms and reminders still need to be allowed to show.
            askForNotificationsOnce()
            return
        }
        prefs.edit().putBoolean("asked_notifications", true).apply() // the dialog below asks for both
        dlg()
            .setTitle(R.string.mic_title)
            .setMessage(R.string.mic_message)
            .setPositiveButton(R.string.dlg_continue) { _, _ ->
                val wanted = if (Build.VERSION.SDK_INT >= 33) arrayOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS) else arrayOf(Manifest.permission.RECORD_AUDIO)
                requestPermissions(wanted, REQ_MIC)
            }
            .setNegativeButton(R.string.dlg_not_now, null)
            .show()
    }

    @Deprecated("Deprecated in Java")
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_LOC) {
            if (LocationService.allowed(this)) {
                startLocation()
                // "Allow all the time" lets it come back by itself after the phone restarts.
                if (!LocationService.background(this)) {
                    dlg()
                        .setTitle(R.string.bg_title)
                        .setMessage(R.string.bg_message)
                        .setPositiveButton(R.string.dlg_continue) { _, _ -> requestPermissions(arrayOf(Manifest.permission.ACCESS_BACKGROUND_LOCATION), REQ_BG) }
                        .setNegativeButton(R.string.dlg_not_now, null)
                        .show()
                }
            } else {
                info(R.string.err_location_off)
            }
            js("window.__locationChanged&&__locationChanged()")
            return
        }
        if (requestCode == REQ_SETUP) { js("window.__setupChanged&&__setupChanged()"); return }
        if (requestCode == REQ_CAL) {
            if (CalendarSync.granted(this)) CalendarSync.setOn(this, true) else CalendarSync.denied(this)
            return
        }
        if (requestCode == REQ_HEALTH) { finishHealth(); return }
        if (requestCode == REQ_BG) { js("window.__locationChanged&&__locationChanged()"); return }
        if (requestCode != REQ_MIC) return
        val granted = hasMic()
        if (granted && wantCapture) startCapture()
        if (!granted && (wantDictation || wantCapture)) info(R.string.err_mic_off)
        wantDictation = false
        wantCapture = false
        js("window.__captureChanged&&__captureChanged()")
    }

    // ---------- dictation ----------

    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    private var held = false
    private var heard = ""

    /** Finger down on the mic: listen until the finger lifts, even through pauses in speech. */
    private fun holdStart() {
        if (dictation != null) return
        if (CaptureService.active) { info(R.string.err_stop_listening); return }
        if (!hasMic()) { wantDictation = true; requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQ_MIC); return }
        held = true
        heard = ""
        if (WakeService.active) {
            // Let the wake word hand over the recognizer first, or this one fails as busy.
            WakeService.pauseFor(this, true)
            main.postDelayed({ if (held && dictation == null) startDictation() }, WakeService.HANDOVER_MS)
        } else {
            startDictation()
        }
    }

    /** Finger up: stop listening and keep what was heard. */
    private fun holdEnd() {
        held = false
        val r = dictation ?: return
        try { r.stopListening() } catch (e: Exception) { stopDictation(); return }
        // If the recognizer never answers, close it anyway.
        main.postDelayed({ if (!held && dictation === r) stopDictation() }, 2500)
    }

    private var dictAttempt = -1
    private var dictErrors = 0
    private var dictReady = false

    private fun listenOnce(r: SpeechRecognizer) {
        dictReady = false
        r.startListening(Speech.intent(this, true))
        // A recognizer that never answers (a broken voice-input setting): move to the next one.
        main.postDelayed({ if (held && dictation === r && !dictReady) nextRecognizer(r, Speech.NO_START) }, 4500)
    }

    /** This recognizer failed: try the next way the phone can do speech, or say why. */
    private fun nextRecognizer(r: SpeechRecognizer, error: Int) {
        if (dictation !== r) return
        r.destroy()
        dictation = null
        if (dictAttempt + 1 < Speech.count(this) && held) {
            dictAttempt++
            main.postDelayed({ if (held && dictation == null) startDictation() }, 300)
        } else {
            dictAttempt = -1
            stopDictation()
            // Last resort: the phone's own speech window. It works where the quiet recognizers refuse to start.
            val started = error != SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS && try {
                startActivityForResult(Speech.windowIntent(this), REQ_SPEECH); true
            } catch (e: Exception) { false }
            if (!started) android.widget.Toast.makeText(this, getString(R.string.err_speech, Speech.why(error), error), android.widget.Toast.LENGTH_LONG).show()
        }
    }

    private fun startDictation() {
        if (dictAttempt < 0) dictAttempt = Speech.good(this).coerceIn(0, Speech.count(this) - 1)
        val r = Speech.make(this, dictAttempt)
        dictation = r
        r.setRecognitionListener(object : RecognitionListener {
            override fun onPartialResults(b: android.os.Bundle?) = say(b)
            override fun onResults(b: android.os.Bundle?) {
                dictErrors = 0
                val t = text(b)
                if (t != null) { heard = (heard + " " + t).trim(); send(heard); Speech.remember(this@MainActivity, dictAttempt) }
                if (held && dictation === r) restart(r) else stopDictation()
            }
            override fun onError(error: Int) {
                if (dictation !== r) return
                if (!dictReady || Speech.tryNext(error)) { main.post { nextRecognizer(r, error) }; return }
                if (error == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS || ++dictErrors > 30) {
                    android.widget.Toast.makeText(this@MainActivity, getString(R.string.err_listen, Speech.why(error)), android.widget.Toast.LENGTH_LONG).show()
                    stopDictation(); return
                }
                if (held) restart(r) else stopDictation()
            }
            override fun onReadyForSpeech(params: android.os.Bundle?) { dictReady = true }
            override fun onBeginningOfSpeech() { dictReady = true }
            override fun onRmsChanged(rmsdB: Float) {}
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onEvent(eventType: Int, params: android.os.Bundle?) {}
            private fun text(b: android.os.Bundle?) = b?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.takeIf { it.isNotBlank() }
            private fun say(b: android.os.Bundle?) { val t = text(b) ?: return; send((heard + " " + t).trim()) }
            private fun send(t: String) = js("window.__dictation&&__dictation(${JSONObject.quote(t)},false)")
            private fun restart(r: SpeechRecognizer) = main.postDelayed({ if (held && dictation === r) try { listenOnce(r) } catch (e: Exception) { nextRecognizer(r, Speech.NO_START) } }, 150)
        })
        try { listenOnce(r) } catch (e: Exception) { nextRecognizer(r, Speech.NO_START); return }
        js("window.__dictationState&&__dictationState(true)")
    }

    private fun stopDictation() {
        held = false
        dictAttempt = -1
        dictation?.destroy()
        dictation = null
        WakeService.pauseFor(this, false)
        js("window.__dictationState&&__dictationState(false)")
    }

    // ---------- listening all day ----------

    /** Turning it on needs a yes to a plain warning first, once, and the microphone permission. */
    private fun setCapture(on: Boolean) {
        if (!on) {
            startService(Intent(this, CaptureService::class.java).setAction(CaptureService.ACTION_STOP))
            return
        }
        if (!prefs.getBoolean("capture_consent", false)) {
            dlg()
                .setTitle(R.string.cap_title)
                .setMessage(R.string.cap_message)
                .setPositiveButton(R.string.cap_ok) { _, _ -> prefs.edit().putBoolean("capture_consent", true).apply(); setCapture(true) }
                .setNegativeButton(R.string.dlg_cancel) { _, _ -> js("window.__captureChanged&&__captureChanged()") }
                .setOnCancelListener { js("window.__captureChanged&&__captureChanged()") }
                .show()
            return
        }
        if (!hasMic()) {
            wantCapture = true
            val wanted = if (Build.VERSION.SDK_INT >= 33) arrayOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS) else arrayOf(Manifest.permission.RECORD_AUDIO)
            requestPermissions(wanted, REQ_MIC)
            return
        }
        startCapture()
    }

    private fun startCapture() {
        stopDictation()
        startForegroundService(Intent(this, CaptureService::class.java))
    }

    // ---------- location ----------

    /** Turning it on needs a yes to a plain note first, once, and the location permission. */
    private fun setLocation(on: Boolean) {
        if (!on) {
            startService(Intent(this, LocationService::class.java).setAction(LocationService.ACTION_STOP))
            return
        }
        if (!prefs.getBoolean("location_consent", false)) {
            dlg()
                .setTitle(R.string.loc_title)
                .setMessage(R.string.loc_message)
                .setPositiveButton(R.string.dlg_turn_on) { _, _ -> prefs.edit().putBoolean("location_consent", true).apply(); setLocation(true) }
                .setNegativeButton(R.string.dlg_cancel) { _, _ -> js("window.__locationChanged&&__locationChanged()") }
                .setOnCancelListener { js("window.__locationChanged&&__locationChanged()") }
                .show()
            return
        }
        if (!LocationService.allowed(this)) {
            requestPermissions(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION), REQ_LOC)
            return
        }
        startLocation()
    }

    private fun setupFix(id: String) {
        val pkg = android.net.Uri.parse("package:$packageName")
        fun open(i: Intent) { try { startActivity(i) } catch (e: Exception) { startActivity(Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, pkg)) } }
        when (id) {
            "notifications" -> requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_SETUP)
            "location" -> requestPermissions(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION), REQ_SETUP)
            "location_always" -> if (!LocationService.allowed(this)) requestPermissions(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION), REQ_SETUP)
                else requestPermissions(arrayOf(Manifest.permission.ACCESS_BACKGROUND_LOCATION), REQ_BG)
            "tracking" -> setLocation(true)
            "battery" -> open(Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, pkg))
            "alarms" -> open(Intent(android.provider.Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, pkg))
            "mic" -> requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQ_SETUP)
            "contacts" -> requestPermissions(arrayOf(Manifest.permission.READ_CONTACTS), REQ_SETUP)
            "installs" -> open(Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, pkg))
            "listener" -> open(Intent(android.provider.Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
        }
    }

    private fun startLocation() {
        prefs.edit().putBoolean(LocationService.KEY_ON, true).apply()
        startForegroundService(Intent(this, LocationService::class.java))
    }

    // ---------- wake word ----------

    private fun setWake(on: Boolean) {
        if (!on) {
            startService(Intent(this, WakeService::class.java).setAction(WakeService.ACTION_STOP))
            return
        }
        if (!prefs.getBoolean("wake_consent", false)) {
            dlg()
                .setTitle(R.string.wake_title)
                .setMessage(R.string.wake_message)
                .setPositiveButton(R.string.dlg_turn_on) { _, _ -> prefs.edit().putBoolean("wake_consent", true).apply(); setWake(true) }
                .setNegativeButton(R.string.dlg_cancel) { _, _ -> js("window.__voiceChanged&&__voiceChanged()") }
                .setOnCancelListener { js("window.__voiceChanged&&__voiceChanged()") }
                .show()
            return
        }
        if (!hasMic()) { requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQ_MIC); return }
        if (CaptureService.active) { info(R.string.err_stop_listening_mic); return }
        prefs.edit().putBoolean(WakeService.KEY_ON, true).apply()
        startForegroundService(Intent(this, WakeService::class.java))
    }

    // ---------- health ----------

    /** Turning it on needs a plain note first, once, then Health Connect's own permission screen. */
    private fun setHealth(on: Boolean) {
        if (!on) { HealthSync.off(this); return }
        if (!HealthSync.available(this)) {
            info(R.string.err_health_missing)
            return
        }
        if (!prefs.getBoolean("health_consent", false)) {
            dlg()
                .setTitle(R.string.health_title)
                .setMessage(R.string.health_message)
                .setPositiveButton(R.string.dlg_continue) { _, _ -> prefs.edit().putBoolean("health_consent", true).apply(); setHealth(true) }
                .setNegativeButton(R.string.dlg_cancel) { _, _ -> js("window.__healthChanged&&__healthChanged()") }
                .setOnCancelListener { js("window.__healthChanged&&__healthChanged()") }
                .show()
            return
        }
        Thread {
            val missing = HealthSync.missing(this).toTypedArray()
            runOnUiThread {
                when {
                    missing.isEmpty() -> finishHealth()
                    Build.VERSION.SDK_INT >= 34 -> requestPermissions(missing, REQ_HEALTH)
                    else -> try {
                        // Android 12 and 13: the Health Connect app asks.
                        val i = Intent("androidx.health.ACTION_REQUEST_PERMISSIONS")
                            .putExtra("androidx.health.connect.client.EXTRA_REQUEST_PERMISSIONS", missing)
                            .setPackage("com.google.android.apps.healthdata")
                        @Suppress("DEPRECATION") startActivityForResult(i, REQ_HEALTH)
                    } catch (e: Exception) { info(R.string.err_health_open) }
                }
            }
        }.start()
    }

    /** After the permission screen: if anything was allowed, switch on and send now. */
    private fun finishHealth() {
        Thread {
            val granted = HealthSync.permissions.size - HealthSync.missing(this).size
            runOnUiThread {
                if (granted > 0) {
                    prefs.edit().putBoolean(HealthSync.KEY_ON, true).apply()
                    HealthSync.syncSoon(this, true)
                } else {
                    info(R.string.err_health_none)
                }
                js("window.__healthChanged&&__healthChanged()")
            }
        }.start()
    }

    // ---------- the phone's calendars ----------

    /** On asks for calendar access first if needed; the answer comes back through onRequestPermissionsResult. */
    private fun calendarSync(on: Boolean) {
        if (!on) { CalendarSync.setOn(this, false); return }
        if (!CalendarSync.granted(this)) { requestPermissions(arrayOf(Manifest.permission.READ_CALENDAR), REQ_CAL); return }
        CalendarSync.setOn(this, true)
    }

    // ---------- unlock with the lock screen ----------

    @Volatile private var unlockPrompt = false

    private fun confirmUnlock(): Boolean {
        if (!Unlock.has(this)) { Log.i(TAG, "confirm unlock: no remembered key"); return false }
        if (!(getSystemService(android.app.KeyguardManager::class.java)?.isDeviceSecure ?: false)) { Log.i(TAG, "confirm unlock: no screen lock"); return false }
        if (!resumed) { Log.i(TAG, "confirm unlock: app not in front"); return false }
        if (unlockPrompt) return true // one check at a time; the open one answers
        unlockPrompt = true
        runOnUiThread { showUnlockPrompt() }
        return true
    }

    /** The platform check (fingerprint, strong face or the screen lock). No CryptoObject: a pass refreshes the time-bound keystore key. */
    private fun showUnlockPrompt() {
        fun done(ok: Boolean) {
            unlockPrompt = false
            js("window.__unlockDone&&window.__unlockDone($ok)")
        }
        if (isFinishing || isDestroyed) { unlockPrompt = false; return }
        val prompt = try {
            android.hardware.biometrics.BiometricPrompt.Builder(this)
                .setTitle(getString(R.string.unlock_title))
                .setSubtitle(getString(R.string.unlock_subtitle))
                .setAllowedAuthenticators(android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG or android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL)
                .build()
        } catch (e: Exception) { Log.w(TAG, "confirm unlock: no prompt (${e.javaClass.simpleName})"); done(false); return }
        val cb = object : android.hardware.biometrics.BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: android.hardware.biometrics.BiometricPrompt.AuthenticationResult) {
                Log.i(TAG, "confirm unlock: passed, unlocking")
                Thread {
                    val ok = Unlock.ensure(this@MainActivity, force = true)
                    Log.i(TAG, "confirm unlock: server unlocked=$ok")
                    runOnUiThread { done(ok) }
                }.start()
            }
            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                Log.i(TAG, "confirm unlock: stopped ($errorCode)")
                done(false)
            }
            // onAuthenticationFailed (one wrong finger) is not the end: the prompt stays and the user tries again.
        }
        try {
            prompt.authenticate(android.os.CancellationSignal(), mainExecutor, cb)
        } catch (e: Exception) { Log.w(TAG, "confirm unlock: could not show (${e.javaClass.simpleName})"); done(false) }
    }

    // ---------- vibration ----------

    /** The page's buzzes; the rules (Vibration switch, screen, calls, Do Not Disturb, 100 ms) live in [Haptics]. */
    private fun haptic(kind: String) = Haptics.play(this, kind)

    // ---------- debug ----------

    /** Debug builds only: `adb shell am start ... --es server URL --es token TOKEN` skips typing on the phone. */
    private fun takeDebugExtras(i: Intent?): Boolean {
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0 || i == null) return false
        val e = prefs.edit()
        var any = false
        i.getStringExtra("server")?.let { e.putString("base", it); any = true }
        i.getStringExtra("token")?.let { e.putString("tok", Vault.seal(it)); any = true }
        e.apply()
        return any
    }

    /** The page, read once. */
    private val page: String by lazy { assets.open("index.html").bufferedReader().use { it.readText() } }

    /**
     * Only the page's own inline scripts (the theme boot script in the head and the main one) may run, each named by its SHA-256 (security review #23). The page can read the token
     * through [Bridge.getConfig], so a slipped-in script must never run. Nothing else loads: no outside script,
     * style, image, frame or form. The user's own server address stays allowed for API calls.
     */
    private val pageCsp: String by lazy {
        val hashes = Safety.scriptHashes(page).joinToString(" ")
        "default-src 'none'; script-src $hashes; style-src 'unsafe-inline'; connect-src http: https:; img-src data:; font-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    }

    /** What the page may ask the app to do. Only the page from HOST can reach it (see shouldOverrideUrlLoading). */
    inner class Bridge {
        /** The page calls this once it has started, so the app knows this version works. */
        @JavascriptInterface
        fun pageReady() { pageOk = true; runOnUiThread { openPendingThread(); openPendingView(); deliverShare(); askForMicrophoneOnce() } }

        @JavascriptInterface
        fun getConfig(): String = JSONObject()
            .put("base", prefs.getString("base", null) ?: BuildConfig.DEFAULT_SERVER)
            .put("tok", Vault.open(prefs.getString("tok", null)))
            .toString()

        @JavascriptInterface
        fun saveConfig(base: String, tok: String) {
            prefs.edit().putString("base", base).putString("tok", Vault.seal(tok)).apply()
            LanScan.remember(this@MainActivity, base) // the next scan tries this server first (Tailscale cannot be swept)
        }

        /** A short sound effect: send, error, approval. Off when the phone is silent or Sound effects is off. */
        @JavascriptInterface
        fun sfx(name: String) {
            Sfx.play(this@MainActivity, name)
        }

        @JavascriptInterface
        fun sfxEnabled(): Boolean = Sfx.enabled(this@MainActivity)

        @JavascriptInterface
        fun setSfx(on: Boolean) {
            Sfx.setEnabled(this@MainActivity, on)
        }

        /** The device key from sign-in ("remember this phone"), kept sealed. */
        @JavascriptInterface
        fun saveDevice(json: String) {
            Unlock.save(this@MainActivity, json)
        }

        /** Unlock this account on the server with the remembered key (after a server restart). Waits for the answer. */
        @JavascriptInterface
        fun unlockNow(): Boolean = Unlock.ensure(this@MainActivity)

        /**
         * The unlock key needs a recent phone unlock and did not open: confirm it is the user with the phone's own lock
         * screen check, then unlock. True when the check is shown; the answer comes as `window.__unlockDone(ok)`.
         * False (and no callback) when there is no remembered key, no screen lock, or the app is not in front.
         */
        @JavascriptInterface
        fun confirmUnlock(): Boolean = this@MainActivity.confirmUnlock()

        /** This phone's own id (32 hex), the same after signing out and in again. Not a secret. */
        @JavascriptInterface
        fun deviceUid(): String = DeviceId.get(this@MainActivity)

        /** Sign out for good on this phone: the server forgets the remembered key too. */
        @JavascriptInterface
        fun forgetDevice() {
            Unlock.forget(this@MainActivity)
        }

        @JavascriptInterface
        fun clearConfig() {
            prefs.edit().remove("tok").apply()
        }

        @JavascriptInterface
        fun setTheme(dark: Boolean) {
            prefs.edit().putInt("theme_dark", if (dark) 1 else 0).apply()
            runOnUiThread { setBars(dark) }
        }

        /** The Vibration switch in Settings, mirrored here so a stale page cannot bypass it. */
        @JavascriptInterface
        fun setHaptics(on: Boolean) { prefs.edit().putBoolean("haptics", on).apply() }

        /** Developer settings in the page, mirrored so the assistant shortcut can show its working. */
        @JavascriptInterface
        fun setDevMode(on: Boolean) { prefs.edit().putBoolean(KEY_DEV_MODE, on).apply() }

        @JavascriptInterface
        fun haptic(kind: String) {
            runOnUiThread { this@MainActivity.haptic(kind) }
        }

        @JavascriptInterface
        fun postNotice(json: String) {
            Notices.postFromPage(this@MainActivity, json)
        }

        @JavascriptInterface
        fun hasDictation(): Boolean = Speech.available(this@MainActivity)

        @JavascriptInterface
        fun holdStart() {
            runOnUiThread { this@MainActivity.holdStart() }
        }

        @JavascriptInterface
        fun holdEnd() {
            runOnUiThread { this@MainActivity.holdEnd() }
        }

        @JavascriptInterface
        fun takeOauth(): String {
            val t = oauthLink
            oauthLink = ""
            return t
        }

        /** Open a sign-in page in the phone's browser. https with a real host only, never a lookalike scheme. */
        @JavascriptInterface
        fun openUrl(url: String) {
            val u = Safety.signInUrl(url)
            if (u == null) {
                Log.w("Safety", "blocked a sign-in link")
                return
            }
            runOnUiThread { startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(u))) }
        }

        /**
         * Look for AssistX servers on the Wi-Fi and on Tailscale. Each one found calls `__lanFound(json)` with
         * `base`, `host`, `name`, `via` ("wifi" or "tailscale"), `version`, `setup`; the end calls `__lanDone()`.
         */
        @JavascriptInterface
        fun scanLan() {
            LanScan.start(this@MainActivity,
                { s -> val q = JSONObject.quote(s.toString()); runOnUiThread { js("window.__lanFound&&__lanFound($q)") } },
                { runOnUiThread { js("window.__lanDone&&__lanDone()") } })
        }

        /** Share plain text (a list) through Android's share sheet. Text only, capped. */
        @JavascriptInterface
        fun shareText(title: String, text: String) {
            val send = Intent(Intent.ACTION_SEND).setType("text/plain")
                .putExtra(Intent.EXTRA_SUBJECT, title.take(120))
                .putExtra(Intent.EXTRA_TEXT, text.take(20000))
            runOnUiThread { startActivity(Intent.createChooser(send, title.take(120).ifBlank { null })) }
        }

        @JavascriptInterface
        fun updateInfo(): String = Updater.json(this@MainActivity, prefs.getBoolean("auto_update", true))

        @JavascriptInterface
        fun checkUpdate() {
            runOnUiThread { Updater.check(this@MainActivity, false) }
        }

        @JavascriptInterface
        fun installUpdate() {
            runOnUiThread { Updater.install(this@MainActivity) }
        }

        @JavascriptInterface
        fun setAutoUpdate(on: Boolean) {
            prefs.edit().putBoolean("auto_update", on).apply()
        }

        @JavascriptInterface
        fun captureState(): String = if (CaptureService.active) "on" else "off"

        @JavascriptInterface
        fun setCapture(on: Boolean) {
            runOnUiThread { this@MainActivity.setCapture(on) }
        }

        /** Copy the server's alarms and reminders into the phone's alarm clock now. */
        @JavascriptInterface
        fun syncAlarms() {
            Alarms.syncAsync(this@MainActivity)
        }

        @JavascriptInterface
        fun alarmStatus(): String = this@MainActivity.alarmStatus()

        @JavascriptInterface
        fun locationState(): String = JSONObject()
            .put("on", LocationService.active).put("allowed", LocationService.allowed(this@MainActivity))
            .put("background", LocationService.background(this@MainActivity)).put("last", LocationService.last ?: JSONObject.NULL).toString()

        /** What the first-run checklist needs to know: which permissions and settings are in place. */
        @JavascriptInterface
        fun setupState(): String {
            val a = this@MainActivity
            val rm = getSystemService(android.app.role.RoleManager::class.java)
            return JSONObject()
                .put("notifications", checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)
                .put("location", LocationService.allowed(a))
                .put("location_always", LocationService.background(a))
                .put("tracking", LocationService.active)
                .put("battery", getSystemService(android.os.PowerManager::class.java).isIgnoringBatteryOptimizations(packageName))
                .put("alarms", getSystemService(android.app.AlarmManager::class.java).canScheduleExactAlarms())
                .put("mic", hasMic())
                .put("installs", packageManager.canRequestPackageInstalls())
                .put("listener", NotifyListener.allowed(a))
                .put("contacts", checkSelfPermission(Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED)
                .put("assistant", try { rm.isRoleHeld(android.app.role.RoleManager.ROLE_ASSISTANT) } catch (e: Exception) { false })
                .toString()
        }

        /** The button next to a checklist item: ask for the permission or open the right system screen. */
        @JavascriptInterface
        fun setupFix(id: String) {
            runOnUiThread { this@MainActivity.setupFix(id) }
        }

        @JavascriptInterface
        fun setLocation(on: Boolean) {
            runOnUiThread { this@MainActivity.setLocation(on) }
        }

        /** Is AssistX the phone's assistant, is the wake word on, may it open over other apps? */
        @JavascriptInterface
        fun voiceState(): String {
            val rm = getSystemService(android.app.role.RoleManager::class.java)
            val isAssistant = try { rm.isRoleHeld(android.app.role.RoleManager.ROLE_ASSISTANT) } catch (e: Exception) { false }
            return JSONObject().put("assistant", isAssistant).put("wake", WakeService.active)
                .put("overlay", android.provider.Settings.canDrawOverlays(this@MainActivity))
                .put("speech", prefs.getBoolean(KEY_VOICE_SPEECH, true)).toString()
        }

        /** Open the phone's "Digital assistant app" choice. */
        @JavascriptInterface
        fun openAssistantSettings() {
            runOnUiThread {
                val tries = listOf(Intent(android.provider.Settings.ACTION_VOICE_INPUT_SETTINGS), Intent(android.provider.Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS))
                for (i in tries) { try { startActivity(i); return@runOnUiThread } catch (e: Exception) { } }
            }
        }

        @JavascriptInterface
        fun openOverlaySettings() {
            runOnUiThread { startActivity(Intent(android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION, android.net.Uri.parse("package:$packageName"))) }
        }

        @JavascriptInterface
        fun setWake(on: Boolean) {
            runOnUiThread { this@MainActivity.setWake(on) }
        }

        /** Speak answers out loud on the voice screen (Settings > Voice). */
        @JavascriptInterface
        fun setSpeech(on: Boolean) { prefs.edit().putBoolean(KEY_VOICE_SPEECH, on).apply() }

        /** Open the voice card now (the same one the assistant button opens). */
        @JavascriptInterface
        fun notifyState(): String = JSONObject().put("allowed", NotifyListener.allowed(this@MainActivity)).put("watching", JSONArray(NotifyListener.watched(this@MainActivity).toList())).toString()

        @JavascriptInterface
        fun notifyApps(): String = NotifyListener.seenApps(this@MainActivity)

        @JavascriptInterface
        fun openNotifySettings() {
            runOnUiThread { startActivity(Intent(android.provider.Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        }

        /** An automation changed: ask the server again which apps to watch. */
        @JavascriptInterface
        fun syncNotify() {
            Thread { NotifyListener.refresh(this@MainActivity) }.start()
        }
        @JavascriptInterface
        fun talk() {
            runOnUiThread { startActivity(Intent(this@MainActivity, AssistActivity::class.java)) }
        }

        @JavascriptInterface
        fun healthState(): String = JSONObject()
            .put("available", HealthSync.available(this@MainActivity)).put("on", HealthSync.on(this@MainActivity))
            .put("last", HealthSync.last(this@MainActivity) ?: JSONObject.NULL).toString()

        @JavascriptInterface
        fun setHealth(on: Boolean) {
            runOnUiThread { this@MainActivity.setHealth(on) }
        }

        @JavascriptInterface
        fun syncHealth() {
            HealthSync.syncSoon(this@MainActivity, true)
        }

        @JavascriptInterface
        fun openAlarmSettings(kind: String) {
            runOnUiThread { this@MainActivity.openAlarmSettings(kind) }
        }

        /** Google Home stays native: permission and credentials never enter the WebView. */
        @JavascriptInterface
        fun googleHomeState(): String = GoogleHome.state().toString()

        @JavascriptInterface
        fun googleHomeConnect() {
            runOnUiThread { GoogleHome.connect(this@MainActivity) { r -> runOnUiThread { js("window.__googleHomeChanged&&__googleHomeChanged(${JSONObject.quote(r.toString())})") } } }
        }

        @JavascriptInterface
        fun googleHomeSync() {
            GoogleHome.syncServer(this@MainActivity) { r -> runOnUiThread { js("window.__googleHomeChanged&&__googleHomeChanged(${JSONObject.quote(r.toString())})") } }
        }

        /** The page heard `phone.action`: fetch and do the phone's waiting actions now. */
        @JavascriptInterface
        fun phoneActions() { PhoneActions.pollAsync(this@MainActivity) }

        @JavascriptInterface
        fun readPhoto() { runOnUiThread { choosePhoto() } }

        /** Read the phone's own calendars (school, sport, shared ones) and send the next two weeks to the server. */
        @JavascriptInterface
        fun calendarSync(on: Boolean) { runOnUiThread { this@MainActivity.calendarSync(on) } }

        /** `{"on":bool,"granted":bool,"count":int,"last_sync":"ISO or empty","error":"text or empty"}` */
        @JavascriptInterface
        fun calendarState(): String = CalendarSync.state(this@MainActivity)
    }

    companion object {
        const val HOST = "appassets.androidplatform.net"
        private const val TAG = "MainActivity"
        private const val REQ_MIC = 21
        private const val REQ_FILE = 22
        private const val REQ_LOC = 23
        private const val REQ_BG = 24
        private const val REQ_HEALTH = 25
        private const val REQ_SETUP = 26
        private const val REQ_SPEECH = 29
        private const val REQ_CAMERA = 27
        private const val REQ_PHOTO = 28
        private const val REQ_CAL = 30
        const val EXTRA_THREAD = "thread_id"
        const val EXTRA_OPEN = "open"
        const val KEY_DEV_MODE = "dev_mode"
        const val KEY_VOICE_SPEECH = "voice_speech"
        val OPEN_VIEWS = setOf("calendar", "alarms", "new-event", "new-alarm", "new-chat")
    }
}
