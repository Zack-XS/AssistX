package app.assistant

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.util.Log
import org.json.JSONObject
import java.io.ByteArrayOutputStream

/**
 * One frame of the screen, then it stops. Android needs a foreground service of type mediaProjection to hold the
 * screen share, so this lives for about a second: started by ScreenCaptureActivity right after the user said yes,
 * it takes the newest frame after ~400 ms (the prompt is gone by then), stops the share and itself, and hands a
 * JPEG to ScreenShot. A hard stop after 10 s. No wake lock, no timer left behind (docs/quality/android-battery.md).
 */
class ScreenCaptureService : Service() {
    private var worker: HandlerThread? = null
    private var handler: Handler? = null
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var reader: ImageReader? = null
    private var id = ""
    @Volatile private var done = false
    private var started = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Foreground first: Android 14 and up only hands out the share to a running mediaProjection service.
        try {
            startForeground(NOTE_ID, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } catch (e: Exception) {
            Log.w(TAG, "could not start in front (${e.javaClass.simpleName})")
            intent?.getStringExtra(ScreenShot.EXTRA_ID)?.let { ScreenShot.finish(this, it, ScreenShot.fail("The screen could not be captured.")) }
            stopSelf()
            return START_NOT_STICKY
        }
        if (started) { Log.i(TAG, "already capturing"); return START_NOT_STICKY } // one frame at a time
        started = true
        val i = intent
        id = i?.getStringExtra(ScreenShot.EXTRA_ID)?.let { Safety.actionId(it) } ?: ""
        @Suppress("DEPRECATION")
        val data: Intent? = if (i == null) null else if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(EXTRA_DATA, Intent::class.java) else i.getParcelableExtra<Intent>(EXTRA_DATA)
        if (i == null || id.isEmpty() || data == null) { Log.w(TAG, "started without a share"); end(ScreenShot.fail("The screen could not be captured.")); return START_NOT_STICKY }
        val t = HandlerThread("screen-shot").also { it.start() }
        worker = t
        val h = Handler(t.looper)
        handler = h
        h.postDelayed({ end(ScreenShot.fail("The screen could not be captured in time.")) }, 10_000)
        try {
            val sw = i.getIntExtra(EXTRA_W, 0).takeIf { it > 0 } ?: resources.displayMetrics.widthPixels
            val sh = i.getIntExtra(EXTRA_H, 0).takeIf { it > 0 } ?: resources.displayMetrics.heightPixels
            val (w, hh) = ImageFit.fit(sw, sh, MAX_LONG)
            val dpi = ImageFit.dpi(i.getIntExtra(EXTRA_DPI, resources.configuration.densityDpi), maxOf(sw, sh), maxOf(w, hh))
            val mp = getSystemService(MediaProjectionManager::class.java).getMediaProjection(i.getIntExtra(EXTRA_CODE, 0), data)
                ?: throw IllegalStateException("no projection")
            projection = mp
            // Android 14 and up: the callback must be registered before the virtual display is made.
            mp.registerCallback(object : MediaProjection.Callback() {
                override fun onStop() { h.post { end(ScreenShot.fail("The screen share was stopped.")) } }
            }, h)
            val r = ImageReader.newInstance(w, hh, PixelFormat.RGBA_8888, 2)
            reader = r
            display = mp.createVirtualDisplay("assistant-screen", w, hh, dpi, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, r.surface, null, h)
            Log.i(TAG, "capturing ${w}x$hh")
            h.postDelayed({ grab(0) }, SETTLE_MS)
        } catch (e: Exception) {
            Log.w(TAG, "capture failed to start (${e.javaClass.simpleName})")
            end(ScreenShot.fail("The screen could not be captured."))
        }
        return START_NOT_STICKY
    }

    /** The newest frame; a few more tries if none has come yet. Runs on [worker]. */
    private fun grab(tries: Int) {
        if (done) return
        val img = try { reader?.acquireLatestImage() } catch (e: Exception) { null }
        if (img == null) {
            if (tries < 15) handler?.postDelayed({ grab(tries + 1) }, 100) else end(ScreenShot.fail("No picture of the screen came."))
            return
        }
        val out = try {
            val w = img.width
            val h = img.height
            val plane = img.planes[0]
            val px = ImageFit.crop(plane.buffer, w, h, plane.rowStride, plane.pixelStride) // drops the row padding
            img.close()
            stopShare() // the frame is in: the share ends now, before the encoding
            val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            bmp.copyPixelsFromBuffer(java.nio.ByteBuffer.wrap(px))
            val jpg = ByteArrayOutputStream()
            bmp.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, jpg)
            bmp.recycle()
            JSONObject().put("ok", true).put("image", java.util.Base64.getEncoder().encodeToString(jpg.toByteArray()))
                .put("mime", "image/jpeg").put("width", w).put("height", h)
        } catch (e: Exception) {
            try { img.close() } catch (x: Exception) { }
            Log.w(TAG, "could not read the frame (${e.javaClass.simpleName})")
            ScreenShot.fail("The screen could not be captured.")
        }
        end(out)
    }

    private fun stopShare() {
        try { display?.release() } catch (e: Exception) { }
        display = null
        val p = projection
        projection = null
        try { p?.stop() } catch (e: Exception) { }
        try { reader?.close() } catch (e: Exception) { }
        reader = null
    }

    /** Answer once, stop the share and the service. Called from the main thread and [worker]. */
    @Synchronized
    private fun end(out: JSONObject) {
        if (done) return
        done = true
        stopShare()
        if (id.isNotEmpty()) ScreenShot.finish(this, id, out)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        synchronized(this) {
            if (!done) {
                done = true
                stopShare()
                if (id.isNotEmpty()) ScreenShot.finish(this, id, ScreenShot.fail("The screen could not be captured."))
            }
        }
        handler?.removeCallbacksAndMessages(null)
        worker?.quitSafely()
        super.onDestroy()
    }

    /** A small, silent notice while the share is held (about a second). */
    private fun note(): Notification {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CH, getString(R.string.ch_screen_share), NotificationManager.IMPORTANCE_LOW).apply {
            setSound(null, null); enableVibration(false); setShowBadge(false)
        })
        return Notification.Builder(this, CH)
            .setSmallIcon(R.drawable.ic_stat_assistx)
            .setContentTitle(getString(R.string.shot_fgs_title))
            .setCategory(Notification.CATEGORY_SERVICE)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val TAG = "ScreenCaptureService"
        private const val CH = "screen_share"
        private const val NOTE_ID = 7302
        const val EXTRA_CODE = "code"
        const val EXTRA_DATA = "data"
        const val EXTRA_W = "w"
        const val EXTRA_H = "h"
        const val EXTRA_DPI = "dpi"
        private const val MAX_LONG = 1280
        private const val JPEG_QUALITY = 80
        private const val SETTLE_MS = 400L
    }
}
