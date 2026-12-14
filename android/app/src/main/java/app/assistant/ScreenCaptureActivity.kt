package app.assistant

import android.app.Activity
import android.content.Intent
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.util.Log

/**
 * See-through and without animation: it only shows Android's own screen-share prompt, then hands the yes to
 * ScreenCaptureService and closes, so the picture shows what was under it. Asked every time; nothing is kept.
 */
class ScreenCaptureActivity : Activity() {
    private var id: String? = null
    private var asked = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        noAnimation()
        val want = intent?.getStringExtra(ScreenShot.EXTRA_ID)?.let { Safety.actionId(it) }
        if (!ScreenShot.isPending(want)) {
            Log.i(TAG, "no screen share is waiting (old notification)")
            finish()
            return
        }
        id = want
        if (savedInstanceState?.getBoolean(KEY_ASKED) == true) { asked = true; return } // recreated while the prompt shows
        val mpm = getSystemService(MediaProjectionManager::class.java)
        try {
            // Android 14 and up: the whole screen, not the single-app choice.
            val i = if (Build.VERSION.SDK_INT >= 34) mpm.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay()) else mpm.createScreenCaptureIntent()
            @Suppress("DEPRECATION") startActivityForResult(i, REQ)
            asked = true
        } catch (e: Exception) {
            Log.w(TAG, "no screen-share prompt (${e.javaClass.simpleName})")
            ScreenShot.finish(this, want!!, ScreenShot.fail("This phone cannot share its screen."))
            finish()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(KEY_ASKED, asked)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ) return
        val id = id ?: run { finish(); return }
        if (resultCode != RESULT_OK || data == null) {
            Log.i(TAG, "the user did not share the screen")
            ScreenShot.finish(this, id, ScreenShot.fail("The screen was not shared."))
            finish()
            return
        }
        val b = windowManager.maximumWindowMetrics.bounds
        val svc = Intent(this, ScreenCaptureService::class.java)
            .putExtra(ScreenShot.EXTRA_ID, id)
            .putExtra(ScreenCaptureService.EXTRA_CODE, resultCode)
            .putExtra(ScreenCaptureService.EXTRA_DATA, data)
            .putExtra(ScreenCaptureService.EXTRA_W, b.width())
            .putExtra(ScreenCaptureService.EXTRA_H, b.height())
            .putExtra(ScreenCaptureService.EXTRA_DPI, resources.configuration.densityDpi)
        try {
            startForegroundService(svc) // allowed: this screen is visible
        } catch (e: Exception) {
            Log.w(TAG, "could not start the capture (${e.javaClass.simpleName})")
            ScreenShot.finish(this, id, ScreenShot.fail("The screen could not be captured."))
        }
        finish()
    }

    override fun finish() {
        super.finish()
        noAnimation()
    }

    private fun noAnimation() {
        if (Build.VERSION.SDK_INT >= 34) {
            overrideActivityTransition(OVERRIDE_TRANSITION_OPEN, 0, 0)
            overrideActivityTransition(OVERRIDE_TRANSITION_CLOSE, 0, 0)
        } else {
            @Suppress("DEPRECATION") overridePendingTransition(0, 0)
        }
    }

    companion object {
        private const val TAG = "ScreenCapture"
        private const val REQ = 41
        private const val KEY_ASKED = "asked"
    }
}
