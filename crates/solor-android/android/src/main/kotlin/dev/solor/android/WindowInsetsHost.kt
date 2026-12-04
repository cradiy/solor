package dev.solor.android

import android.graphics.Color
import android.graphics.Insets
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowManager

internal class WindowInsetsHost(
    private val window: Window,
    private val container: View,
    private val publish: (IntArray) -> Unit,
) {
    private var latest: WindowInsets? = null
    private var applicationManaged = false

    fun apply(insets: WindowInsets) {
        latest = insets
        val safe = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        val ime = insets.getInsets(WindowInsets.Type.ime())
        val consumed = if (applicationManaged) Insets.NONE else Insets.max(safe, ime)
        container.setPadding(consumed.left, consumed.top, consumed.right, consumed.bottom)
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
