package dev.solor.android

import android.app.Activity
import android.graphics.PixelFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.FrameLayout
import java.util.concurrent.atomic.AtomicBoolean

internal object Bridge {
    init { System.loadLibrary("solor_app") }

    @JvmStatic external fun attach(view: SolorView, surface: Surface, width: Int, height: Int, density: Float)
    @JvmStatic external fun detachSurface()
    @JvmStatic external fun destroy()
    @JvmStatic external fun active(active: Boolean)
    @JvmStatic external fun poll(): Boolean
    @JvmStatic external fun draw(timestamp: Long): Long
    @JvmStatic external fun touch(action: Int, id: Int, x: Float, y: Float)
    @JvmStatic external fun back(): Boolean
}

class SolorActivity : Activity() {
    private lateinit var view: SolorView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        view = SolorView(this)
        val container = FrameLayout(this)
        container.addView(view, FrameLayout.LayoutParams(-1, -1))
        if (Build.VERSION.SDK_INT in 30..34) {
            @Suppress("DEPRECATION")
            window.setDecorFitsSystemWindows(false)
        }
        if (Build.VERSION.SDK_INT >= 30) {
            val lightBars = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            container.setOnApplyWindowInsetsListener { host, insets ->
                val safe = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                host.setPadding(safe.left, safe.top, safe.right, safe.bottom)
                host.windowInsetsController?.setSystemBarsAppearance(lightBars, lightBars)
                insets
            }
        }
        setContentView(container)
    }

    override fun onResume() {
        super.onResume()
        view.resume()
    }

    override fun onPause() {
        view.pause()
        super.onPause()
    }

    override fun onDestroy() {
        view.dispose()
        super.onDestroy()
    }

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        if (!view.hasSession || Bridge.back()) super.onBackPressed()
    }
}

internal class SolorView(private val activity: SolorActivity) : SurfaceView(activity), SurfaceHolder.Callback {
    private val handler = Handler(Looper.getMainLooper())
    private val choreographer = Choreographer.getInstance()
    private val wakeQueued = AtomicBoolean()
    private val contacts = mutableSetOf<Int>()
    private var resumed = false
    private var attached = false
    private var queued = false
    @Volatile private var disposed = false
    var hasSession = false
        private set

    private val delayedFrame = Runnable { requestFrame() }
    private val frame = Choreographer.FrameCallback { timestamp ->
        queued = false
        if (resumed && attached && !disposed) {
            val delay = Bridge.draw(timestamp)
            if (delay == 0L) requestFrame()
            else if (delay > 0L) handler.postDelayed(delayedFrame, delay)
        }
    }

    init {
        holder.setFormat(PixelFormat.RGBA_8888)
        holder.addCallback(this)
    }

    fun wake() {
        if (disposed || wakeQueued.getAndSet(true)) return
        handler.post {
            wakeQueued.set(false)
            if (hasSession && !disposed) {
                if (Bridge.poll()) requestFrame() else activity.finish()
            }
        }
    }

    fun updateTitle(title: String) { activity.title = title }

    private fun requestFrame() {
        handler.removeCallbacks(delayedFrame)
        if (!queued && resumed && attached && !disposed) {
            queued = true
            choreographer.postFrameCallback(frame)
        }
    }

    private fun stopFrames() {
        handler.removeCallbacks(delayedFrame)
        choreographer.removeFrameCallback(frame)
        queued = false
    }

    private fun focusChanged() {
        if (hasSession) Bridge.active(resumed && attached && hasWindowFocus())
    }

    override fun onWindowFocusChanged(focused: Boolean) {
        super.onWindowFocusChanged(focused)
        if (!focused) cancelTouches()
        focusChanged()
        requestFrame()
    }

    fun resume() {
        resumed = true
        focusChanged()
        wake()
    }

    fun pause() {
        resumed = false
        cancelTouches()
        focusChanged()
        stopFrames()
    }

    fun dispose() {
        disposed = true
        stopFrames()
        if (hasSession) Bridge.destroy()
        hasSession = false
    }

    override fun surfaceCreated(holder: SurfaceHolder) {}

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (disposed || width <= 0 || height <= 0) return
        Bridge.attach(this, holder.surface, width, height, resources.displayMetrics.density)
        hasSession = true
        attached = true
        focusChanged()
        wake()
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        if (!attached || disposed) return
        cancelTouches()
        attached = false
        stopFrames()
        focusChanged()
        Bridge.detachSurface()
    }

    private fun cancelTouches() {
        for (id in contacts) Bridge.touch(3, id, 0f, 0f)
        contacts.clear()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!resumed || !attached) return false
        val index = event.actionIndex
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val id = event.getPointerId(index)
                contacts.add(id)
                Bridge.touch(0, id, event.getX(index), event.getY(index))
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val id = event.getPointerId(index)
                contacts.remove(id)
                Bridge.touch(1, id, event.getX(index), event.getY(index))
            }
            MotionEvent.ACTION_MOVE -> for (i in 0 until event.pointerCount) {
                val id = event.getPointerId(i)
                if (id in contacts) Bridge.touch(2, id, event.getX(i), event.getY(i))
            }
            MotionEvent.ACTION_CANCEL -> cancelTouches()
        }
        requestFrame()
        return true
    }
}
