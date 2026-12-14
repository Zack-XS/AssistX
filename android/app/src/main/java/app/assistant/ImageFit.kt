package app.assistant

import java.nio.ByteBuffer

/**
 * Pure size and pixel math for pictures that leave the phone (a screenshot, a shared photo). No Android classes,
 * so it is unit tested on the JVM (ImageFitTest).
 */
object ImageFit {
    /** (width, height) scaled down so the long side is at most [maxLong], keeping the shape. Never scaled up, never 0. */
    fun fit(w: Int, h: Int, maxLong: Int): Pair<Int, Int> {
        require(w > 0 && h > 0 && maxLong > 0) { "sizes must be positive" }
        val long = maxOf(w, h)
        if (long <= maxLong) return w to h
        val s = maxLong.toDouble() / long
        return if (w >= h) maxLong to maxOf(1, Math.round(h * s).toInt()) else maxOf(1, Math.round(w * s).toInt()) to maxLong
    }

    /** The screen density scaled with the picture, so the virtual display lays out like the real one. */
    fun dpi(dpi: Int, fromLong: Int, toLong: Int): Int = maxOf(1, Math.round(dpi.toDouble() * toLong / maxOf(1, fromLong)).toInt())

    /** Bytes at the end of each row of an ImageReader plane that are padding, not pixels. */
    fun rowPadding(width: Int, rowStride: Int, pixelStride: Int): Int = rowStride - pixelStride * width

    /**
     * The [w] x [h] RGBA pixels of a plane, packed with no row padding (rowStride can be wider than w * pixelStride,
     * and the last row may stop at its last pixel). The buffer's position is not kept.
     */
    fun crop(src: ByteBuffer, w: Int, h: Int, rowStride: Int, pixelStride: Int): ByteArray {
        require(w > 0 && h > 0 && pixelStride >= 4 && rowStride >= w * pixelStride) { "bad plane" }
        val out = ByteArray(w * h * 4)
        val b = src.duplicate()
        // Moved through java.nio.Buffer: ByteBuffer.position(int) returning ByteBuffer is missing on older Android.
        val at = b as java.nio.Buffer
        var o = 0
        for (y in 0 until h) {
            val row = y * rowStride
            if (pixelStride == 4) {
                at.position(row)
                b.get(out, o, w * 4)
                o += w * 4
            } else {
                for (x in 0 until w) {
                    at.position(row + x * pixelStride)
                    b.get(out, o, 4)
                    o += 4
                }
            }
        }
        return out
    }
}
