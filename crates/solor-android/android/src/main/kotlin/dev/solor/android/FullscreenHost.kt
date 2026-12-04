package dev.solor.android

import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController

internal class FullscreenHost(private val view: View, private val changed: (Boolean) -> Unit) {
    private data class Bars(val visible: Int, val behavior: Int)

    private val status = WindowInsets.Type.statusBars()
    private val navigation = WindowInsets.Type.navigationBars()
    private val bars = status or navigation
    private var previous: Bars? = null
    private var confirmed = false

    fun setEnabled(enabled: Boolean): Boolean {
        val saved = previous
        if (enabled == (saved != null)) return true
        val controller = view.windowInsetsController ?: return false
        if (enabled) {
            val insets = view.rootWindowInsets
            val visible = (if (insets?.isVisible(status) != false) status else 0) or
                (if (insets?.isVisible(navigation) != false) navigation else 0)
            previous = Bars(visible, controller.systemBarsBehavior)
            controller.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(bars)
            insets?.let(::onInsets)
        } else if (saved != null) {
            previous = null
            controller.systemBarsBehavior = saved.behavior
            if (saved.visible != 0) controller.show(saved.visible)
            val hidden = bars and saved.visible.inv()
            if (hidden != 0) controller.hide(hidden)
            publish(false)
        }
        view.requestApplyInsets()
        return true
    }

    fun onInsets(insets: WindowInsets) {
        publish(previous != null && !insets.isVisible(status) && !insets.isVisible(navigation))
    }

    private fun publish(fullscreen: Boolean) {
        if (confirmed == fullscreen) return
        confirmed = fullscreen
        changed(fullscreen)
    }
}
