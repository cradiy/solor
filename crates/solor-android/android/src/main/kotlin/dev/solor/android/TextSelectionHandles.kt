package dev.solor.android

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.PopupWindow
import kotlin.math.roundToInt

internal class AndroidTextHandles(
    val direction: Int,
    val hasText: Boolean,
    val allSelected: Boolean,
    val anchor: FloatArray?,
    val head: FloatArray?,
    val editor: FloatArray?,
)

internal class TextSelectionHandles(private val view: SolorView) {
    private companion object {
        const val WORD = 0
        const val INSERTION = 1
        const val ANCHOR = 2
        const val HEAD = 3
    }

    private val anchor = Handle(ANCHOR)
    private val head = Handle(HEAD)
    private val visible = Rect()
    private val location = IntArray(2)
    private var session = 0L
    private var editor: RectF? = null

    fun selectWord(session: Long, x: Float, y: Float) = Bridge.imeSelectAt(session, x, y, WORD)

    fun open(session: Long) { this.session = session }

    fun isOpen() = session != 0L

    fun editorBounds(): RectF? = editor

    private fun updateDragging() = view.textHandleDragging(anchor.dragging || head.dragging)

    fun close() {
        session = 0L
        editor = null
        anchor.hide()
        head.hide()
    }

    fun update(): AndroidTextHandles? {
        if (session == 0L) return null
        val state = Bridge.imeHandles(session) ?: return null
        val bounds = state.editor?.let { (left, top, right, bottom) -> RectF(left, top, right, bottom) }
        if (bounds == null || !view.getLocalVisibleRect(visible) ||
            !bounds.intersect(visible.left.toFloat(), visible.top.toFloat(), visible.right.toFloat(), visible.bottom.toFloat())) {
            editor = null
            anchor.hide()
            head.hide()
            return state
        }
        editor = bounds
        view.getLocationInWindow(location)
        val a = state.anchor
        val h = state.head
        val anchorOnLeft = if (a != null && h != null && a[1] < h[3] && h[1] < a[3] && a[0] != h[0]) {
            a[0] < h[0]
        } else state.direction > 0
        anchor.show(a, bounds, false, anchorOnLeft)
        head.show(h, bounds, state.direction == 0, !anchorOnLeft)
        return state
    }

    private inner class Handle(private val endpoint: Int) : View(view.context) {
        private val extent get() = (48 * resources.displayMetrics.density).roundToInt().coerceAtLeast(1)
        private val popup = PopupWindow(this, extent, extent, false).apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            isClippingEnabled = false
            inputMethodMode = PopupWindow.INPUT_METHOD_NOT_NEEDED
            animationStyle = 0
        }
        private var attribute = 0
        private var drawable: Drawable? = null
        private var rect: FloatArray? = null
        private var insertion = false
        var dragging = false
            private set
        private var moved = false
        private var pointerOffsetX = 0f
        private var pointerOffsetY = 0f
        private var placedX = 0
        private var placedY = 0

        init { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }

        fun show(caret: FloatArray?, bounds: RectF, collapsed: Boolean, left: Boolean) {
            if (caret == null || caret[0] < bounds.left || caret[0] >= bounds.right ||
                caret[3] <= bounds.top || caret[3] > bounds.bottom) {
                if (!dragging) hide()
                return
            }
            val next = when {
                collapsed -> android.R.attr.textSelectHandle
                left -> android.R.attr.textSelectHandleLeft
                else -> android.R.attr.textSelectHandleRight
            }
            val styleChanged = attribute != next
            if (styleChanged) {
                attribute = next
                val styled = context.obtainStyledAttributes(null, intArrayOf(next), android.R.attr.textViewStyle, 0)
                try { drawable = styled.getDrawable(0)?.mutate() }
                finally { styled.recycle() }
            }
            val image = drawable ?: return hide()
            rect = caret
            insertion = collapsed
            val size = extent
            val width = image.intrinsicWidth.coerceIn(1, size)
            val height = image.intrinsicHeight.coerceIn(1, size)
            val hotspot = if (collapsed) .5f else if (left) .75f else .25f
            val drawableLeft = ((size - width) * hotspot).roundToInt()
            val drawn = image.bounds
            if (styleChanged || drawn.left != drawableLeft || drawn.right != drawableLeft + width || drawn.bottom != height) {
                image.setBounds(drawableLeft, 0, drawableLeft + width, height)
                invalidate()
            }
            val x = (location[0] + caret[0] - drawableLeft - width * hotspot).roundToInt()
            val y = (location[1] + caret[3]).roundToInt()
            if (!popup.isShowing) {
                popup.width = size
                popup.height = size
                popup.showAtLocation(view, Gravity.TOP or Gravity.LEFT, x, y)
            } else if (x != placedX || y != placedY || popup.width != size) {
                popup.update(x, y, size, size)
            }
            placedX = x
            placedY = y
        }

        fun hide() {
            if (dragging) {
                dragging = false
                updateDragging()
            }
            rect = null
            if (popup.isShowing) popup.dismiss()
        }

        override fun onDraw(canvas: Canvas) { drawable?.draw(canvas) }

        override fun onTouchEvent(event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    val caret = rect ?: return false
                    dragging = true
                    updateDragging()
                    moved = false
                    pointerOffsetX = caret[0] - event.rawX
                    pointerOffsetY = (caret[1] + caret[3]) / 2 - event.rawY
                }
                MotionEvent.ACTION_MOVE -> if (dragging) {
                    moved = true
                    move(event)
                }
                MotionEvent.ACTION_UP -> {
                    if (dragging && moved) move(event)
                    if (dragging && !moved && insertion) view.openTextEditMenu(session)
                    stopDrag()
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> stopDrag()
            }
            return true
        }

        private fun stopDrag() {
            if (!dragging) return
            dragging = false
            updateDragging()
            view.requestFrame()
        }

        private fun move(event: MotionEvent) {
            val bounds = editor ?: return
            val x = (event.rawX + pointerOffsetX).coerceIn(bounds.left, bounds.right)
            val y = (event.rawY + pointerOffsetY).coerceIn(bounds.top, bounds.bottom)
            if (Bridge.imeSelectAt(session, x, y, if (insertion) INSERTION else endpoint)) view.selectionChanged()
        }
    }
}
