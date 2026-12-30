package dev.solor.android

import android.graphics.Color
import android.graphics.Insets
import android.os.Build
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsAnimation
import android.view.WindowManager

internal class WindowInsetsHost(
    private val window: Window,
    private val container: View,
    private val publish: (IntArray) -> Unit,
    private val publishSystemGestureEdges: (Int, Int) -> Unit,
) {
    private var latest: WindowInsets? = null
    private var applicationManaged = false
    private var imeAnimation: WindowInsetsAnimation? = null

    init {
        container.setWindowInsetsAnimationCallback(object : WindowInsetsAnimation.Callback(
            DISPATCH_MODE_CONTINUE_ON_SUBTREE
        ) {
            override fun onPrepare(animation: WindowInsetsAnimation) {
                if (animation.typeMask and WindowInsets.Type.ime() == 0) return
                imeAnimation = animation
                if (Build.VERSION.SDK_INT == 30) {
                    // Android 11 can cancel without onEnd. Wait through pre-draw for onStart.
                    container.postOnAnimation {
                        container.post {
                            if (imeAnimation === animation && animation !== started) onEnd(animation)
                        }
                    }
                }
            }

            private var started: WindowInsetsAnimation? = null

            override fun onStart(
                animation: WindowInsetsAnimation,
                bounds: WindowInsetsAnimation.Bounds,
            ): WindowInsetsAnimation.Bounds {
                if (animation === imeAnimation) started = animation
                return bounds
            }

            override fun onProgress(
                insets: WindowInsets,
                runningAnimations: MutableList<WindowInsetsAnimation>,
            ): WindowInsets {
                if (imeAnimation != null) update(insets)
                return insets
            }

            override fun onEnd(animation: WindowInsetsAnimation) {
                if (imeAnimation !== animation) return
                imeAnimation = null
                started = null
                latest?.let(::update)
            }
        })
    }

    fun apply(insets: WindowInsets) {
        latest = insets
        // The layout pass between onPrepare and onStart already contains the end state.
        if (imeAnimation == null) update(insets)
    }

    private fun update(insets: WindowInsets) {
        val safe = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        val ime = insets.getInsets(WindowInsets.Type.ime())
        val gestures = insets.getInsets(WindowInsets.Type.systemGestures())
        val consumed = if (applicationManaged) Insets.NONE else Insets.max(safe, ime)
        // Keep the SurfaceView at a stable height. Rust applies bottom IME avoidance at layout.
        container.setPadding(consumed.left, consumed.top, consumed.right, if (applicationManaged) 0 else safe.bottom)
        publishSystemGestureEdges(
            (gestures.left - consumed.left).coerceAtLeast(0),
            (gestures.right - consumed.right).coerceAtLeast(0),
        )
        publish(intArrayOf(
            safe.left, safe.top, safe.right, safe.bottom,
            ime.left, ime.top, ime.right, ime.bottom,
            consumed.left, consumed.top, consumed.right, consumed.bottom,
        ))
    }

    @Suppress("DEPRECATION")
    fun useApplicationInsets() {
        if (applicationManaged) return
        applicationManaged = true
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        }
        latest?.let(::apply)
        container.requestApplyInsets()
    }
}
