package dev.solor.android

import android.content.ContentResolver
import android.database.ContentObserver
import android.os.Handler
import android.provider.Settings
import android.util.Log

internal class MotionPreferences(
    private val resolver: ContentResolver,
    private val handler: Handler,
    private val changed: (Float) -> Unit,
) {
    var scale = read() ?: 1f
        private set
    private var observer: ContentObserver? = null

    fun resume() {
        if (observer != null) return
        val next = object : ContentObserver(handler) {
            override fun onChange(selfChange: Boolean) {
                if (observer === this) refresh()
            }
        }
        try {
            val uri = Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE)
            resolver.registerContentObserver(uri, false, next)
            observer = next
        } catch (error: RuntimeException) {
            Log.w("Solor", "Unable to observe Android motion preferences", error)
        }
        refresh()
    }

    fun pause() {
        val registered = observer ?: return
        observer = null
        resolver.unregisterContentObserver(registered)
    }

    private fun refresh() {
        val next = read() ?: return
        if (scale == next) return
        scale = next
        changed(next)
    }

    private fun read(): Float? = try {
        Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
            .takeIf { it.isFinite() && it >= 0f }
    } catch (error: RuntimeException) {
        Log.w("Solor", "Unable to read Android motion preferences", error)
        null
    }
}
