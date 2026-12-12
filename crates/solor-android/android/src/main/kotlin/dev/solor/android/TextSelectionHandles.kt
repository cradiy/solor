package dev.solor.android

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.os.Build
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.Magnifier
import android.widget.PopupWindow
import kotlin.math.abs
import kotlin.math.roundToInt

internal class AndroidTextHandles(
    val direction: Int,
    val readOnly: Boolean,
    val hasText: Boolean,
    val allSelected: Boolean,
    val scrollLeft: Boolean,
    val scrollRight: Boolean,
    val scrollAbove: Boolean,
    val scrollBelow: Boolean,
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
    private val touchSlop = ViewConfiguration.get(view.context).scaledTouchSlop
    private var session = 0L
    private var editor: RectF? = null
    private var scrollLeft = false
    private var scrollRight = false
    private var scrollAbove = false
    private var scrollBelow = false
    private var magnifier: Magnifier? = null
    private var magnifierX = 0f
    private var magnifierY = 0f

    fun selectWord(session: Long, x: Float, y: Float) = Bridge.imeSelectAt(session, x, y, WORD)

    fun open(session: Long) { this.session = session }

    fun isOpen() = session != 0L

    fun editorBounds(): RectF? = editor

    private fun movingHandle() = when {
        anchor.magnifying -> anchor
        head.magnifying -> head
        else -> null
    }

    fun beforeFrame(time: Long) { movingHandle()?.scrollFrame(time) }

    fun needsScrollFrame() = movingHandle()?.scrolling == true

    private fun updateDragging() {
        val dragging = anchor.dragging || head.dragging
        if (!dragging) dismissMagnifier()
        view.textHandleDragging(dragging)
    }

    fun dismissMagnifier() {
        magnifier?.dismiss()
        magnifier = null
    }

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
        if (bounds == null || bounds.isEmpty || !view.getLocalVisibleRect(visible) ||
            !bounds.intersect(visible.left.toFloat(), visible.top.toFloat(), visible.right.toFloat(), visible.bottom.toFloat())) {
            editor = null
            anchor.hide()
            head.hide()
            return state
        }
        editor = bounds
        if (state.readOnly && state.direction == 0) {
            anchor.hide()
            head.hide()
            return state
        }
        scrollLeft = state.scrollLeft
        scrollRight = state.scrollRight
        scrollAbove = state.scrollAbove
        scrollBelow = state.scrollBelow
        view.getLocationInWindow(location)
        val a = state.anchor
        val h = state.head
        val anchorOnLeft = if (a != null && h != null && a[1] < h[3] && h[1] < a[3] && a[0] != h[0]) {
            a[0] < h[0]
        } else state.direction > 0
        anchor.show(a, bounds, false, anchorOnLeft)
        head.show(h, bounds, state.direction == 0, !anchorOnLeft)
        updateMagnifier(when {
            anchor.magnifying -> a
            head.magnifying -> h
            else -> null
        }, bounds)
        movingHandle()?.afterScroll()
        return state
    }

    private fun updateMagnifier(caret: FloatArray?, bounds: RectF) {
        if (Build.VERSION.SDK_INT < 29 || caret == null || !view.holder.surface.isValid) {
            dismissMagnifier()
            return
        }
        val (x, top, _, bottom) = caret
        val visibleTop = maxOf(top, bounds.top)
        val visibleBottom = minOf(bottom, bounds.bottom)
        if (x < bounds.left || x >= bounds.right || visibleTop >= visibleBottom) {
            dismissMagnifier()
            return
        }
        val y = (visibleTop + visibleBottom) / 2
        val lens = magnifier ?: Magnifier.Builder(view).build().also { magnifier = it }
        if (x == magnifierX && y == magnifierY && lens.position != null) {
            lens.update()
        } else {
            lens.show(x, y)
            magnifierX = x
            magnifierY = y
        }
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
        val magnifying get() = dragging && moved
        private var downX = 0f
        private var downY = 0f
        private var pointerOffsetX = 0f
        private var pointerOffsetY = 0f
        private var pointerX = 0f
        private var pointerY = 0f
        var scrolling = false
            private set
        private var scrollTime = 0L
        private var scrollPending = false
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
                stopScrolling()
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
                    if (anchor.dragging || head.dragging) return false
                    dragging = true
                    updateDragging()
                    moved = false
                    downX = event.rawX
                    downY = event.rawY
                    pointerOffsetX = caret[0] - downX
                    pointerOffsetY = (caret[1] + caret[3]) / 2 - downY
                }
                MotionEvent.ACTION_MOVE -> if (dragging) {
                    if (!moved && passedTouchSlop(event)) {
                        moved = true
                        view.requestFrame()
                    }
                    if (moved) move(event)
                }
                MotionEvent.ACTION_UP -> {
                    if (dragging) {
                        if (moved || passedTouchSlop(event)) {
                            recordPointer(event)
                            selectAtPointer()
                        } else if (insertion) view.openTextEditMenu(session)
                    }
                    stopDrag()
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> stopDrag()
            }
            return true
        }

        private fun passedTouchSlop(event: MotionEvent) =
            abs(event.rawX - downX) > touchSlop || abs(event.rawY - downY) > touchSlop

        private fun stopDrag() {
            if (!dragging) return
            dragging = false
            stopScrolling()
            updateDragging()
            view.requestFrame()
        }

        private fun move(event: MotionEvent) {
            recordPointer(event)
            if (!scrollPending) selectAtPointer()
            val atEdge = horizontalVelocity() != 0f || verticalVelocity() != 0f
            if (atEdge && !scrolling) {
                scrolling = true
                view.requestFrame()
            } else if (!atEdge) {
                scrolling = false
                scrollTime = 0L
            }
        }

        private fun recordPointer(event: MotionEvent) {
            pointerX = event.rawX + pointerOffsetX
            pointerY = event.rawY + pointerOffsetY
        }

        private fun selectAtPointer() {
            val bounds = editor ?: return
            val insetX = minOf(0.5f, bounds.width() / 2)
            val x = pointerX.coerceIn(bounds.left + insetX, bounds.right - insetX)
            val inset = minOf(0.5f, bounds.height() / 2)
            val y = pointerY.coerceIn(bounds.top + inset, bounds.bottom - inset)
            if (Bridge.imeSelectAt(session, x, y, if (insertion) INSERTION else endpoint)) view.selectionChanged()
        }

        private fun horizontalVelocity(): Float {
            val bounds = editor ?: return 0f
            return edgeVelocity(pointerX, bounds.left, bounds.right, scrollLeft, scrollRight)
        }

        private fun verticalVelocity(): Float {
            val bounds = editor ?: return 0f
            return edgeVelocity(pointerY, bounds.top, bounds.bottom, scrollAbove, scrollBelow)
        }

        private fun edgeVelocity(pointer: Float, start: Float, end: Float, before: Boolean, after: Boolean): Float {
            val density = view.resources.displayMetrics.density
            val edge = minOf(24f * density, (end - start) / 4)
            if (edge <= 0f) return 0f
            val backward = if (before) ((start + edge - pointer) / edge).coerceIn(0f, 1f) else 0f
            val forward = if (after) ((pointer - end + edge) / edge).coerceIn(0f, 1f) else 0f
            return (forward - backward) * 480f * density
        }

        fun scrollFrame(time: Long) {
            if (!scrolling || scrollPending) return
            val previous = scrollTime
            scrollTime = time
            if (previous == 0L) return
            val elapsed = ((time - previous) / 1_000_000_000f).coerceIn(0f, .05f)
            val x = horizontalVelocity() * elapsed
            val y = verticalVelocity() * elapsed
            if ((x == 0f && y == 0f) || !Bridge.imeScroll(session, x, y)) stopScrolling()
            else scrollPending = true
        }

        fun afterScroll() {
            if (!scrollPending) return
            scrollPending = false
            selectAtPointer()
        }

        private fun stopScrolling() {
            scrolling = false
            scrollTime = 0L
            scrollPending = false
        }
    }
}
