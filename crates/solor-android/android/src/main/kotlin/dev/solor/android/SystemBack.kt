package dev.solor.android

import android.os.Build
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher

internal class SystemBack(private val activity: SolorActivity, private val view: SolorView) {
    private var registered: OnBackInvokedCallback? = null
    private var preview = false

    @Suppress("DEPRECATION")
    fun update(enabled: Boolean) {
        if (Build.VERSION.SDK_INT < 33) return
        if (!enabled) {
            val callback = registered ?: return
            registered = null
            activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(callback)
            return
        }
        if (registered != null) return
        val callback = if (Build.VERSION.SDK_INT >= 34) {
            object : OnBackAnimationCallback {
                override fun onBackStarted(event: BackEvent) {
                    if (registered !== this || !view.canPreviewBack()) return
                    view.cancelPendingEdgeTouch()
                    preview = true
                    Bridge.back(START, event.swipeEdge, event.progress)
                    view.requestFrame()
                }

                override fun onBackProgressed(event: BackEvent) {
                    if (registered !== this || !preview) return
                    Bridge.back(PROGRESS, event.swipeEdge, event.progress)
                    view.requestFrame()
                }

                override fun onBackCancelled() {
                    if (registered === this) cancel()
                }

                override fun onBackInvoked() {
                    if (registered === this) activity.onBackPressed()
                }
            }
        } else {
            object : OnBackInvokedCallback {
                override fun onBackInvoked() {
                    if (registered === this) activity.onBackPressed()
                }
            }
        }
        activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(
            OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback,
        )
        registered = callback
    }

    fun cancel() {
        if (!preview) return
        preview = false
        Bridge.back(CANCEL, -1, 0f)
        view.requestFrame()
    }

    fun commit(): Boolean {
        preview = false
        val consumed = Bridge.back(COMMIT, -1, 1f)
        if (consumed) view.requestFrame()
        return consumed
    }

    private companion object {
        const val START = 0
        const val PROGRESS = 1
        const val CANCEL = 2
        const val COMMIT = 3
    }
}
