package app.assistant

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import java.io.ByteArrayOutputStream

/**
 * A photo shared to the app, made small enough to send as a picture: JPEG, long side at most 1600 px, quality 85,
 * as base64. The page gets it only when it says it can take pictures (`window.__sharedImage`); otherwise only the
 * text read on the phone goes on, as before.
 */
object SharedImage {
    private const val TAG = "SharedImage"
    const val MAX_LONG = 1600
    const val QUALITY = 85

    /** Base64 of the JPEG, or null when the photo cannot be read. Runs on a background thread. */
    fun encode(ctx: Context, uri: Uri): String? = try {
        val src = ImageDecoder.createSource(ctx.contentResolver, uri)
        val bmp = ImageDecoder.decodeBitmap(src) { d, info, _ ->
            val (w, h) = ImageFit.fit(info.size.width, info.size.height, MAX_LONG)
            d.setTargetSize(w, h) // decoded small, not decoded full and scaled after
            d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.JPEG, QUALITY, out)
        Log.i(TAG, "shared photo made ${bmp.width}x${bmp.height}, ${out.size() / 1024} KB")
        bmp.recycle()
        java.util.Base64.getEncoder().encodeToString(out.toByteArray())
    } catch (e: Exception) {
        Log.w(TAG, "could not read the shared photo (${e.javaClass.simpleName})")
        null
    } catch (e: OutOfMemoryError) {
        Log.w(TAG, "the shared photo was too big to read")
        null
    }

    /** The file name the sharing app gave, plain and short, or empty. */
    fun name(ctx: Context, uri: Uri): String = try {
        ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getString(0) else null
        }.orEmpty().filter { it >= ' ' && it != '/' && it != '\\' }.take(120)
    } catch (e: Exception) {
        ""
    }
}
