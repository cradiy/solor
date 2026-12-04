package dev.solor.android

import android.os.Build
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration

internal class MouseInput(private val configuration: ViewConfiguration) {
    private var gestureDevice: Int? = null
    private var gestureX = 0f
    private var gestureY = 0f

    fun reset() {
        gestureDevice = null
    }

    fun dispatch(event: MotionEvent): Boolean {
        val meta = KeyEvent.normalizeMetaState(event.metaState)
        val modifiers = (if (meta and KeyEvent.META_SHIFT_ON != 0) 1 else 0) or
            (if (meta and KeyEvent.META_CTRL_ON != 0) 2 else 0) or
            (if (meta and KeyEvent.META_ALT_ON != 0) 4 else 0) or
            (if (meta and KeyEvent.META_META_ON != 0) 8 else 0)
        if (Build.VERSION.SDK_INT >= 34 &&
            event.classification == MotionEvent.CLASSIFICATION_TWO_FINGER_SWIPE) {
            dispatchTrackpadScroll(event, modifiers)
            return true
        }

        val action = event.actionMasked
        when (action) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP, MotionEvent.ACTION_MOVE,
            MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE,
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE, MotionEvent.ACTION_HOVER_EXIT,
            MotionEvent.ACTION_CANCEL -> {
                reset()
                Bridge.mouse(action, event.deviceId, event.buttonState, modifiers, event.x, event.y, 0f, 0f)
            }
            MotionEvent.ACTION_SCROLL -> {
                val dx = event.getAxisValue(MotionEvent.AXIS_HSCROLL) * configuration.scaledHorizontalScrollFactor
                val dy = -event.getAxisValue(MotionEvent.AXIS_VSCROLL) * configuration.scaledVerticalScrollFactor
                Bridge.mouse(action, event.deviceId, event.buttonState, modifiers, event.x, event.y, dx, dy)
            }
            else -> return false
        }
        return true
    }

    private fun dispatchTrackpadScroll(event: MotionEvent, modifiers: Int) {
        if (event.actionMasked == MotionEvent.ACTION_CANCEL) {
            reset()
            return
        }
        val device = event.deviceId
        if (event.actionMasked == MotionEvent.ACTION_DOWN || gestureDevice != device) {
            // Gesture coordinates move with the fingers; route scrolling at the original cursor.
            gestureDevice = device
            gestureX = event.x
            gestureY = event.y
        }
        val xAxis = MotionEvent.AXIS_GESTURE_SCROLL_X_DISTANCE
        val yAxis = MotionEvent.AXIS_GESTURE_SCROLL_Y_DISTANCE
        for (index in 0 until event.historySize) {
            scroll(device, modifiers, event.getHistoricalAxisValue(xAxis, index), event.getHistoricalAxisValue(yAxis, index))
        }
        scroll(device, modifiers, event.getAxisValue(xAxis), event.getAxisValue(yAxis))
        if (event.actionMasked == MotionEvent.ACTION_UP) reset()
    }

    private fun scroll(device: Int, modifiers: Int, dx: Float, dy: Float) {
        if (dx != 0f || dy != 0f) {
            Bridge.mouse(MotionEvent.ACTION_SCROLL, device, 0, modifiers, gestureX, gestureY, dx, dy)
        }
    }
}
