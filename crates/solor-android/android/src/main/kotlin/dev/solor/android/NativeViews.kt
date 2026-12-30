package dev.solor.android

import android.view.Gravity
import android.view.View
import android.widget.FrameLayout

internal class NativeViews(private val surface: SolorView) {
    private class Viewport(child: View) : FrameLayout(child.context)

    private val pending = mutableMapOf<View, IntArray?>()

    fun place(child: View, bounds: IntArray?) {
        pending[child] = bounds
        // Unmount can happen while polling tasks, without another frame.
        if (bounds == null) surface.post { applyPlacements() }
    }

    // Attaching a focusable View can reenter Solor. Apply only after the Rust frame returns.
    fun applyPlacements() {
        if (pending.isEmpty()) return
        val root = surface.parent as? FrameLayout ?: return
        for ((child, bounds) in pending) {
            val viewport = child.parent as? Viewport
            if (bounds == null) {
                if (viewport == null) continue
                val focused = child.hasFocus()
                viewport.removeView(child)
                root.removeView(viewport)
                if (focused) surface.requestFocus()
                continue
            }
            if (viewport == null) {
                if (child.parent != null) continue
                val slot = Viewport(child)
                slot.addView(child, bounds.params(4))
                root.addView(slot, bounds.params(0))
            } else {
                viewport.layoutParams = bounds.params(0)
                child.layoutParams = bounds.params(4)
            }
        }
        pending.clear()
    }

    private fun IntArray.params(offset: Int): FrameLayout.LayoutParams =
        FrameLayout.LayoutParams(this[offset + 2], this[offset + 3], Gravity.TOP or Gravity.LEFT).also {
            it.leftMargin = this[offset]
            it.topMargin = this[offset + 1]
        }
}
