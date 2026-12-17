package dev.solor.android

import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent

internal fun dispatchHardwareKey(event: KeyEvent): Boolean {
    val down = when (event.action) {
        KeyEvent.ACTION_DOWN -> true
        KeyEvent.ACTION_UP -> false
        else -> return false
    }
    val scanCode = if (event.isFromSource(InputDevice.SOURCE_KEYBOARD) &&
        event.flags and KeyEvent.FLAG_SOFT_KEYBOARD == 0
    ) event.scanCode else 0
    val name = namedKey(event.keyCode)
    val character = if (name == null) {
        // Resolve shortcut letters through the active layout without control characters.
        val meta = event.metaState and (KeyEvent.META_CTRL_MASK or KeyEvent.META_META_MASK).inv()
        val resolved = event.getUnicodeChar(meta)
        if (scanCode != 0 && meta != 0 && (resolved == 0 || Character.isISOControl(resolved))) {
            event.getUnicodeChar(0)
        } else {
            resolved
        }
    } else {
        0
    }
    val dead = (character and KeyCharacterMap.COMBINING_ACCENT) != 0
    val named = if (dead) "Dead" else name
    if (named == null && (character == 0 || Character.isISOControl(character))) return false

    val modifiers = (if (event.isShiftPressed) 1 else 0) or
        (if (event.isCtrlPressed) 2 else 0) or
        (if (event.isAltPressed) 4 else 0) or
        (if (event.isMetaPressed) 8 else 0)
    return Bridge.key(named, character, scanCode, modifiers, down, down && event.repeatCount > 0)
}

private fun namedKey(code: Int): String? = when (code) {
    KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_DPAD_CENTER -> "Enter"
    KeyEvent.KEYCODE_ESCAPE -> "Escape"
    KeyEvent.KEYCODE_TAB -> "Tab"
    KeyEvent.KEYCODE_DPAD_LEFT -> "ArrowLeft"
    KeyEvent.KEYCODE_DPAD_RIGHT -> "ArrowRight"
    KeyEvent.KEYCODE_DPAD_UP -> "ArrowUp"
    KeyEvent.KEYCODE_DPAD_DOWN -> "ArrowDown"
    KeyEvent.KEYCODE_MOVE_HOME -> "Home"
    KeyEvent.KEYCODE_MOVE_END -> "End"
    KeyEvent.KEYCODE_PAGE_UP -> "PageUp"
    KeyEvent.KEYCODE_PAGE_DOWN -> "PageDown"
    KeyEvent.KEYCODE_INSERT -> "Insert"
    KeyEvent.KEYCODE_DEL -> "Backspace"
    KeyEvent.KEYCODE_FORWARD_DEL -> "Delete"
    KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT -> "Shift"
    KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT -> "Control"
    KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT -> "Alt"
    KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT -> "Meta"
    KeyEvent.KEYCODE_CAPS_LOCK -> "CapsLock"
    KeyEvent.KEYCODE_NUM_LOCK -> "NumLock"
    KeyEvent.KEYCODE_SCROLL_LOCK -> "ScrollLock"
    KeyEvent.KEYCODE_SYSRQ -> "PrintScreen"
    KeyEvent.KEYCODE_BREAK -> "Pause"
    in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "F${code - KeyEvent.KEYCODE_F1 + 1}"
    else -> null
}
