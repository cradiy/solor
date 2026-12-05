package dev.solor.android

import android.content.Context
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.widget.FrameLayout

/** Android compositor surfaces placed below the translucent Solor SurfaceView. */
internal class VideoLayers(
    private val container: FrameLayout,
    private val ui: SolorView,
    private val playback: AudioPlaybackHost,
) {
    private data class Placement(val left: Int, val top: Int, val width: Int, val height: Int)
    private val layers = mutableMapOf<Long, Layer>()
    private val readback = mutableSetOf<Long>()

    fun sync(rectangles: LongArray, fallback: LongArray): LongArray {
        val requested = rectangles.indices.step(5).associate { index ->
            rectangles[index] to Placement(
                rectangles[index + 1].toInt(), rectangles[index + 2].toInt(),
                rectangles[index + 3].toInt(), rectangles[index + 4].toInt(),
            )
        }
        val copying = fallback.toSet()
        val obsolete = layers.keys.filterNot(requested::containsKey)
        for (id in obsolete) {
            layers.remove(id)?.close()
            if (id !in copying) playback.videoSession(id)?.setVideoOutput(null, false)
        }
        for (id in readback - copying) {
            if (id !in requested) playback.videoSession(id)?.setVideoOutput(null, false)
        }
        for (id in copying - readback) playback.videoSession(id)?.setVideoOutput(null, true)
        readback.retainAll(copying)
        readback.addAll(copying)

        val ready = mutableListOf<Long>()
        for ((id, placement) in requested) {
            val session = playback.videoSession(id) ?: continue
            val layer = layers.getOrPut(id) { Layer(container.context, session, placement) }
            layer.place(placement)
            if (layer.ready(placement)) ready.add(id)
        }
        return ready.toLongArray()
    }

    fun close() {
        sync(LongArray(0), LongArray(0))
    }

    private inner class Layer(context: Context, private val session: AudioPlayback, initial: Placement) :
        SurfaceView(context), SurfaceHolder.Callback {
        private var placement = initial
        private var closed = false

        init {
            isFocusable = false
            isClickable = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            holder.addCallback(this)
            addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> ui.wake() }
            container.addView(this, 0, layout(initial))
        }

        fun place(next: Placement) {
            if (placement == next) return
            placement = next
            layoutParams = layout(next)
        }

        fun ready(bounds: Placement): Boolean = holder.surface.isValid &&
            left == ui.left + bounds.left && top == ui.top + bounds.top &&
            width == bounds.width && height == bounds.height

        private fun layout(bounds: Placement) =
            FrameLayout.LayoutParams(bounds.width, bounds.height, Gravity.TOP or Gravity.LEFT).apply {
                leftMargin = bounds.left
                topMargin = bounds.top
            }

        override fun surfaceCreated(holder: SurfaceHolder) {
            if (!closed) {
                session.setVideoOutput(holder.surface, false)
                ui.wake()
            }
        }

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            if (!closed) ui.wake()
        }

        override fun surfaceDestroyed(holder: SurfaceHolder) {
            if (!closed) {
                session.setVideoOutput(null, false)
                ui.wake()
            }
        }

        fun close() {
            closed = true
            holder.removeCallback(this)
            container.removeView(this)
        }
    }
}
