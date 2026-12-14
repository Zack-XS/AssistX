package app.assistant

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.nio.ByteBuffer

/** Picture sizes and the row padding of screen frames. */
class ImageFitTest {
    @Test
    fun theLongSideIsCappedAndTheShapeKept() {
        assertEquals(576 to 1280, ImageFit.fit(1080, 2400, 1280))
        assertEquals(1280 to 576, ImageFit.fit(2400, 1080, 1280))
        assertEquals(1600 to 1200, ImageFit.fit(4000, 3000, 1600))
        assertEquals(1280 to 1280, ImageFit.fit(1440, 1440, 1280))
    }

    @Test
    fun smallPicturesAreNotScaledUpAndNothingBecomesZero() {
        assertEquals(720 to 1280, ImageFit.fit(720, 1280, 1280))
        assertEquals(100 to 50, ImageFit.fit(100, 50, 1600))
        assertEquals(1600 to 1, ImageFit.fit(100_000, 3, 1600))
    }

    @Test(expected = IllegalArgumentException::class)
    fun aZeroSizeIsRefused() {
        ImageFit.fit(0, 100, 1280)
    }

    @Test
    fun theDensityScalesWithThePicture() {
        assertEquals(240, ImageFit.dpi(480, 2560, 1280))
        assertEquals(480, ImageFit.dpi(480, 1280, 1280))
    }

    @Test
    fun rowPaddingIsTheStrideBeyondThePixels() {
        assertEquals(0, ImageFit.rowPadding(576, 576 * 4, 4))
        assertEquals(64, ImageFit.rowPadding(576, 576 * 4 + 64, 4))
    }

    @Test
    fun cropDropsRowPaddingAndToleratesAShortLastRow() {
        // 2 x 2 pixels, rows of 12 bytes (8 of pixels, 4 of padding); the last row stops at its last pixel.
        val src = byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8, -1, -1, -1, -1, 9, 10, 11, 12, 13, 14, 15, 16)
        val out = ImageFit.crop(ByteBuffer.wrap(src), 2, 2, 12, 4)
        assertArrayEquals(byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16), out)
    }

    @Test
    fun cropHandlesAWiderPixelStride() {
        // pixelStride 8: each pixel's 4 bytes are followed by 4 unused ones.
        val src = byteArrayOf(1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8, 0, 0, 0, 0)
        val out = ImageFit.crop(ByteBuffer.wrap(src), 2, 1, 16, 8)
        assertArrayEquals(byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8), out)
    }

    @Test
    fun cropDoesNotMoveTheCallersBuffer() {
        val b = ByteBuffer.wrap(ByteArray(16) { it.toByte() })
        ImageFit.crop(b, 2, 2, 8, 4)
        assertEquals(0, b.position())
    }
}
