package dev.solor.android

import android.os.Handler
import android.view.MotionEvent
import kotlin.math.abs
import kotlin.math.max

/**
 * Buffers a single-finger `ACTION_DOWN` inside Android's left/right `systemGestures` edge zones
 * until it can be distinguished from a system Back swipe.
 *
 * - Stylus, eraser, mouse, non-edge touches, and devices without edge gesture insets bypass
 *   arbitration immediately.
 * - `ACTION_CANCEL` (or `onBackStarted`) drops the buffered touch before Rust ever sees it,
 *   preventing accidental canvas deselection or popup dismissal.
 * - Normal taps (`ACTION_UP`), vertical scrolls, outward drags, multi-touch (`ACTION_POINTER_DOWN`),
 *   and stationary holds flush the buffered `ACTION_DOWN` before delivering subsequent events.
 */
internal class EdgeGestureArbiter(
    private val handler: Handler,
    private val touchSlop: Int,
    private val onFlushDown: (PendingDown, Boolean) -> Unit,
) {
    internal enum class Edge { LEFT, RIGHT }

    internal data class PendingDown(
        val id: Int,
        val x: Float,
        val y: Float,
        val timestamp: Long,
        val edge: Edge,
        val edgeInset: Int,
        var lastX: Float = x,
        var lastY: Float = y,
        var lastTimestamp: Long = timestamp,
        var moved: Boolean = false,
    )

    internal enum class Decision {
        /** Continue dispatching the current `MotionEvent` directly to Rust. */
        FORWARD,
        /** Current `MotionEvent` has been absorbed by arbitration; do not dispatch to Rust. */
        CONSUME,
    }

    private var leftEdge = 0
    private var rightEdge = 0
    private var pending: PendingDown? = null
    private var inwardHoldDeferred = false

    private val holdFlush = Runnable(::flushHeldDown)

    private fun flushHeldDown() {
        val current = pending ?: return
        val inward = inwardDelta(current, current.lastX)
        if (inward <= touchSlop || inwardHoldDeferred) {
            pending = null
            inwardHoldDeferred = false
            onFlushDown(current, current.moved)
        } else {
            inwardHoldDeferred = true
            handler.postDelayed(holdFlush, INWARD_HOLD_FLUSH_DELAY_MS)
        }
    }

    fun updateEdges(left: Int, right: Int) {
        leftEdge = left.coerceAtLeast(0)
        rightEdge = right.coerceAtLeast(0)
    }

    fun cancel() {
        handler.removeCallbacks(holdFlush)
        pending = null
        inwardHoldDeferred = false
    }

    fun handle(event: MotionEvent, viewWidth: Int, timestamp: Long): Decision {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                cancel()
                if (event.getToolType(0) != MotionEvent.TOOL_TYPE_FINGER || viewWidth <= 0) {
                    return Decision.FORWARD
                }
                val x = event.getX(0)
                val edge: Edge
                val inset: Int
                if (leftEdge > 0 && x < leftEdge) {
                    edge = Edge.LEFT
                    inset = leftEdge
                } else if (rightEdge > 0 && x > viewWidth - rightEdge) {
                    edge = Edge.RIGHT
                    inset = rightEdge
                } else {
                    return Decision.FORWARD
                }
                pending = PendingDown(
                    id = event.getPointerId(0),
                    x = x,
                    y = event.getY(0),
                    timestamp = timestamp,
                    edge = edge,
                    edgeInset = inset,
                )
                handler.postDelayed(holdFlush, HOLD_FLUSH_DELAY_MS)
                return Decision.CONSUME
            }

            MotionEvent.ACTION_CANCEL -> {
                if (pending != null) {
                    cancel()
                    return Decision.CONSUME
                }
                return Decision.FORWARD
            }

            MotionEvent.ACTION_UP -> {
                val current = pending ?: return Decision.FORWARD
                if (event.getPointerId(event.actionIndex) == current.id) {
                    flushPending(replayMove = false)
                }
                return Decision.FORWARD
            }

            MotionEvent.ACTION_POINTER_DOWN -> {
                val current = pending ?: return Decision.FORWARD
                flushPending(replayMove = current.moved)
                return Decision.FORWARD
            }

            MotionEvent.ACTION_MOVE -> {
                val current = pending ?: return Decision.FORWARD
                val pointerIndex = event.findPointerIndex(current.id)
                if (pointerIndex < 0) return Decision.CONSUME
                val x = event.getX(pointerIndex)
                val y = event.getY(pointerIndex)
                current.lastX = x
                current.lastY = y
                current.lastTimestamp = timestamp
                current.moved = true

                val dx = x - current.x
                val dy = y - current.y
                val inward = inwardDelta(current, x)
                val escapeThreshold = max(touchSlop * 3f, current.edgeInset.toFloat())

                val isVertical = abs(dy) > touchSlop && abs(dy) >= abs(dx)
                val isOutward = inward < -touchSlop
                val escapedEdge = inward > escapeThreshold
                if (isVertical || isOutward || escapedEdge) {
                    flushPending(replayMove = false)
                    return Decision.FORWARD
                }
                return Decision.CONSUME
            }

            else -> return Decision.FORWARD
        }
    }

    private fun flushPending(replayMove: Boolean) {
        val current = pending ?: return
        handler.removeCallbacks(holdFlush)
        pending = null
        inwardHoldDeferred = false
        onFlushDown(current, replayMove)
    }

    private fun inwardDelta(down: PendingDown, x: Float): Float =
        if (down.edge == Edge.LEFT) x - down.x else down.x - x

    private companion object {
        const val HOLD_FLUSH_DELAY_MS = 120L
        const val INWARD_HOLD_FLUSH_DELAY_MS = 250L
    }
}
