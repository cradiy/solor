package dev.solor.android

import android.text.Editable
import android.text.TextUtils
import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.SurroundingText

internal data class AndroidImeContext(val text: String, val anchor: Int, val head: Int, val offset: Int)

internal class SolorInputConnection(private val view: SolorView, private val session: Long) :
    BaseInputConnection(view, true) {
    private var closed = false
    private var batches = 0
    private var extractedToken: Int? = null

    private fun current() = !closed && view.ownsInput(this)

    override fun getEditable(): Editable? = null

    private fun edit(operation: Int, text: String? = null, a: Int = 0, b: Int = 0): Boolean {
        if (!current() || !Bridge.imeEdit(session, operation, text, a, b)) return false
        view.imeChanged()
        return true
    }

    override fun commitText(text: CharSequence, newCursorPosition: Int) = edit(0, text.toString(), newCursorPosition)
    override fun setComposingText(text: CharSequence, newCursorPosition: Int) = edit(1, text.toString(), newCursorPosition)
    override fun finishComposingText() = edit(2)
    override fun setSelection(start: Int, end: Int) = edit(3, a = start, b = end)
    override fun setComposingRegion(start: Int, end: Int) = edit(4, a = start, b = end)
    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int) = edit(5, a = beforeLength, b = afterLength)
    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int) = edit(6, a = beforeLength, b = afterLength)

    override fun beginBatchEdit(): Boolean {
        if (!current()) return false
        batches++
        return true
    }

    override fun endBatchEdit(): Boolean {
        if (!current() || batches == 0) return false
        batches--
        if (batches == 0) view.imeChanged()
        return batches > 0
    }

    private fun context(before: Int, after: Int): AndroidImeContext? =
        if (current() && before >= 0 && after >= 0) Bridge.imeContext(session, before, after) else null

    override fun getTextBeforeCursor(length: Int, flags: Int): CharSequence? =
        context(length, 0)?.let { it.text.substring(0, minOf(it.anchor, it.head)) }

    override fun getTextAfterCursor(length: Int, flags: Int): CharSequence? =
        context(0, length)?.let { it.text.substring(maxOf(it.anchor, it.head)) }

    override fun getSelectedText(flags: Int): CharSequence? =
        context(0, 0)?.let { if (it.anchor == it.head) null else it.text }

    override fun getSurroundingText(beforeLength: Int, afterLength: Int, flags: Int): SurroundingText? =
        context(beforeLength, afterLength)?.let { SurroundingText(it.text, it.anchor, it.head, it.offset) }

    override fun getCursorCapsMode(reqModes: Int): Int =
        context(Int.MAX_VALUE, 0)?.let { TextUtils.getCapsMode(it.text, maxOf(it.anchor, it.head), reqModes) } ?: 0

    override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? {
        if (request == null || !current()) return null
        extractedToken = if ((flags and InputConnection.GET_EXTRACTED_TEXT_MONITOR) != 0) request.token else null
        return extractedText()
    }

    private fun extractedText(): ExtractedText? = context(Int.MAX_VALUE, Int.MAX_VALUE)?.let { value ->
        ExtractedText().apply {
            text = value.text
            startOffset = value.offset
            partialStartOffset = -1
            partialEndOffset = -1
            selectionStart = value.anchor
            selectionEnd = value.head
        }
    }

    fun updateSelection() {
        if (!current() || batches > 0) return
        val selection = Bridge.imeSelection(session) ?: return
        val manager = view.inputManager()
        manager.updateSelection(view, selection[0], selection[1], selection[2], selection[3])
        val token = extractedToken ?: return
        extractedText()?.let { manager.updateExtractedText(view, token, it) }
    }

    override fun sendKeyEvent(event: KeyEvent): Boolean = current() && view.dispatchKeyEvent(event)

    fun invalidate() {
        closed = true
        batches = 0
        extractedToken = null
    }

    override fun closeConnection() {
        val wasCurrent = current()
        invalidate()
        if (wasCurrent) {
            Bridge.imeEdit(session, 2, null, 0, 0)
            view.imeChanged()
        }
        super.closeConnection()
    }
}
