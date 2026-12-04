package dev.solor.android

import android.view.HapticFeedbackConstants

internal enum class HapticFeedback(val constant: Int, private val minApi: Int) {
    // Matches the feedback values sent by the Rust bridge.
    SELECTION(HapticFeedbackConstants.SEGMENT_TICK, 34),
    CONFIRM(HapticFeedbackConstants.CONFIRM, 30),
    REJECT(HapticFeedbackConstants.REJECT, 30),
    LONG_PRESS(HapticFeedbackConstants.LONG_PRESS, 3),
    GESTURE_START(HapticFeedbackConstants.GESTURE_START, 30),
    GESTURE_END(HapticFeedbackConstants.GESTURE_END, 30);

    companion object {
        fun fromCode(code: Int, apiLevel: Int): HapticFeedback? =
            entries.getOrNull(code)?.takeIf { apiLevel >= it.minApi }
    }
}
