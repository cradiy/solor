package dev.solor.android

import android.content.Context
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import java.io.FileNotFoundException
import java.io.IOException
import java.nio.ByteBuffer

internal class ExtractedVideoFrame(
    @JvmField val width: Int,
    @JvmField val height: Int,
    @JvmField val timestampMicros: Long,
    @JvmField val rgba: ByteArray,
)

internal class VideoFrameExtractor(
    context: Context,
    location: String,
    document: Boolean,
) {
    private val retriever = MediaMetadataRetriever()
    private val durationMicros: Long
    private var closed = false

    init {
        try {
            if (document) {
                val asset = context.contentResolver.openAssetFileDescriptor(Uri.parse(location), "r")
                    ?: throw FileNotFoundException("Media document is unavailable")
                asset.use { descriptor ->
                    val length = descriptor.declaredLength
                    if (length < 0) {
                        retriever.setDataSource(descriptor.fileDescriptor)
                    } else {
                        retriever.setDataSource(descriptor.fileDescriptor, descriptor.startOffset, length)
                    }
                }
            } else {
                retriever.setDataSource(location)
            }
            val hasVideo = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_VIDEO)
            val width = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
                ?.toIntOrNull() ?: 0
            val height = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
                ?.toIntOrNull() ?: 0
            if (hasVideo != "yes" && (width <= 0 || height <= 0)) {
                throw IllegalArgumentException("Source has no video track")
            }
            val durationMs = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull()
                ?.takeIf { it > 0L }
            durationMicros = if (durationMs != null) {
                if (durationMs > Long.MAX_VALUE / 1000L) Long.MAX_VALUE else durationMs * 1000L
            } else {
                -1L
            }
        } catch (error: Throwable) {
            releaseRetriever()
            throw error
        }
    }

    @Synchronized
    @Suppress("unused") // Called from Rust.
    fun frameAt(positionMicros: Long, preview: Boolean): ExtractedVideoFrame {
        check(!closed) { "Android video frame extractor is closed" }
        val requested = positionMicros.coerceAtLeast(0L)
        if (!preview && durationMicros > 0L && requested > 0L && requested >= durationMicros) {
            throw IllegalArgumentException("Requested time is past the last video frame")
        }
        val option = if (preview) {
            MediaMetadataRetriever.OPTION_CLOSEST_SYNC
        } else {
            MediaMetadataRetriever.OPTION_CLOSEST
        }
        val decoded = if (Build.VERSION.SDK_INT >= 28) {
            val params = MediaMetadataRetriever.BitmapParams().apply {
                preferredConfig = Bitmap.Config.ARGB_8888
            }
            retriever.getFrameAtTime(requested, option, params)
        } else {
            retriever.getFrameAtTime(requested, option)
        } ?: throw IOException("No video frame at the requested time")

        val software = if (decoded.config == Bitmap.Config.ARGB_8888) {
            decoded
        } else {
            try {
                decoded.copy(Bitmap.Config.ARGB_8888, false)
                    ?: throw IOException("Could not convert Android video frame to RGBA8")
            } finally {
                decoded.recycle()
            }
        }
        return try {
            val width = software.width
            val height = software.height
            check(width > 0 && height > 0) { "Decoded Android video frame is empty" }
            val rgba = bitmapToRgba8(software, width, height)
            ExtractedVideoFrame(width, height, requested, rgba)
        } finally {
            software.recycle()
        }
    }

    @Synchronized
    @Suppress("unused") // Called from Rust.
    fun close() {
        if (closed) return
        closed = true
        releaseRetriever()
    }

    private fun releaseRetriever() {
        try {
            retriever.release()
        } catch (_: IOException) {
        } catch (_: RuntimeException) {
        }
    }

    private companion object {
        fun bitmapToRgba8(bitmap: Bitmap, width: Int, height: Int): ByteArray {
            val byteCount = Math.multiplyExact(Math.multiplyExact(width, height), 4)
            val pixels = ByteArray(byteCount)
            if (bitmap.config == Bitmap.Config.ARGB_8888 && bitmap.byteCount == byteCount) {
                bitmap.copyPixelsToBuffer(ByteBuffer.wrap(pixels))
                return pixels
            }
            val row = IntArray(width)
            var index = 0
            for (y in 0 until height) {
                bitmap.getPixels(row, 0, width, 0, y, width, 1)
                for (argb in row) {
                    pixels[index++] = (argb shr 16).toByte()
                    pixels[index++] = (argb shr 8).toByte()
                    pixels[index++] = argb.toByte()
                    pixels[index++] = (argb ushr 24).toByte()
                }
            }
            return pixels
        }
    }
}
