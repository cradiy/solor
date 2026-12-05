package dev.solor.android

import android.app.Activity
import android.content.pm.ActivityInfo
import android.util.Log

internal class ScreenOrientationHost(private val activity: Activity) {
    private enum class Mode(val activityOrientation: Int) {
        // Matches the orientation values sent by the Rust bridge.
        AUTOMATIC(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED),
        PORTRAIT(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT),
        LANDSCAPE(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE),
        REVERSE_PORTRAIT(ActivityInfo.SCREEN_ORIENTATION_REVERSE_PORTRAIT),
        REVERSE_LANDSCAPE(ActivityInfo.SCREEN_ORIENTATION_REVERSE_LANDSCAPE),
        LOCKED(ActivityInfo.SCREEN_ORIENTATION_LOCKED),
    }

    private var pending: Mode? = null

    fun request(code: Int): Boolean {
        pending = Mode.entries.getOrNull(code) ?: return false
        return true
    }

    fun applyPending() {
        val orientation = pending?.activityOrientation ?: return
        pending = null
        if (activity.isFinishing) return
        try {
            if (activity.requestedOrientation != orientation) {
                activity.requestedOrientation = orientation
            }
        } catch (error: IllegalStateException) {
            Log.w("Solor", "Android rejected the screen orientation request", error)
        }
    }
}
