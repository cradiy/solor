package dev.solor.android

import android.graphics.Matrix
import android.graphics.Rect
import android.graphics.RectF
import android.os.Build
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.CursorAnchorInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.EditorBoundsInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.SurroundingText
import android.view.inputmethod.TextAttribute
import android.view.inputmethod.TextSnapshot

internal data class AndroidImeContext(val text: String, val anchor: Int, val head: Int, val offset: Int)

internal class AndroidImeEditor(
    val anchor: Int,
    val head: Int,
    private val purpose: Int,
    val action: Int,
    private val decimal: Boolean,
    private val signed: Boolean,
    private val multiline: Boolean,
    val surroundingText: String?,
    val surroundingOffset: Int,
    val textRevision: Long,
) {
    val inputType: Int
        get() = when (purpose) {
            1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
            2 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            3 -> InputType.TYPE_CLASS_PHONE
            4 -> InputType.TYPE_CLASS_NUMBER or
                (if (decimal) InputType.TYPE_NUMBER_FLAG_DECIMAL else 0) or
                (if (signed) InputType.TYPE_NUMBER_FLAG_SIGNED else 0)
            5 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            else -> InputType.TYPE_CLASS_TEXT or (if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0)
        }

    val imeAction = when (action) {
        1 -> EditorInfo.IME_ACTION_DONE
        2 -> EditorInfo.IME_ACTION_GO
        3 -> EditorInfo.IME_ACTION_SEARCH
        4 -> EditorInfo.IME_ACTION_SEND
        5 -> EditorInfo.IME_ACTION_NEXT
        6 -> EditorInfo.IME_ACTION_PREVIOUS
        else -> EditorInfo.IME_ACTION_NONE
    }

    val imeOptions: Int
        get() = EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            (if (imeAction == EditorInfo.IME_ACTION_NONE) EditorInfo.IME_FLAG_NO_ENTER_ACTION else imeAction)
}

internal class AndroidImeAnchor(
    val anchor: Int,
    val head: Int,
    val composingStart: Int,
    val composingText: String?,
    val caret: FloatArray?,
    val editor: FloatArray?,
)

internal class EditorSession(val token: Long) {
    var connection: SolorInputConnection? = null
}

internal class SolorInputConnection(
    private val view: SolorView,
    private val owner: EditorSession,
    editor: AndroidImeEditor,
) : BaseInputConnection(view, true) {
    private val session = owner.token
    private val action = editor.action
    private val imeAction = editor.imeAction
    private var textRevision = editor.textRevision
    private var closed = false
    private var batches = 0
    private var extractedToken: Int? = null
    private var cursorMode = 0
    private var lastCursorAnchor: CursorAnchorInfo? = null

    // Android can discard a new connection after onCreateInputConnection and keep using
    // the previous one. Route selection and cursor updates to the connection the IME uses.
    private fun current(): Boolean {
        if (closed || !view.acceptsInput(owner)) return false
        owner.connection = this
        return true
    }

    override fun getEditable(): Editable? = null

    fun refreshTextContext(): Boolean {
        if (Build.VERSION.SDK_INT < 33 || !current()) return false
        val revision = Bridge.imeTextRevision(session)
        if (revision == 0L || revision == textRevision) return false
        textRevision = revision
        view.inputManager().invalidateInput(view)
        return true
    }

    private fun expectedRevision() = if (Build.VERSION.SDK_INT >= 33) textRevision else 0L

    private inline fun editFromIme(apply: () -> Long): Boolean {
        if (!current()) return false
        val revision = apply()
        if (revision == 0L) {
            refreshTextContext()
            return false
        }
        textRevision = revision
        view.imeChanged()
        return true
    }

    private fun edit(operation: Int, text: String? = null, a: Int = 0, b: Int = 0): Boolean =
        editFromIme { Bridge.imeEdit(session, expectedRevision(), operation, text, a, b) }

    override fun commitText(text: CharSequence, newCursorPosition: Int) = edit(0, text.toString(), newCursorPosition)
    override fun setComposingText(text: CharSequence, newCursorPosition: Int) = edit(1, text.toString(), newCursorPosition)
    override fun finishComposingText() = edit(2)
    override fun setSelection(start: Int, end: Int) = edit(3, a = start, b = end)
    override fun setComposingRegion(start: Int, end: Int) = edit(4, a = start, b = end)
    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int) = edit(5, a = beforeLength, b = afterLength)
    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int) = edit(6, a = beforeLength, b = afterLength)

    override fun replaceText(
        start: Int,
        end: Int,
        text: CharSequence,
        newCursorPosition: Int,
        textAttribute: TextAttribute?,
    ): Boolean = editFromIme {
        Bridge.imeReplaceText(session, expectedRevision(), start, end, text.toString(), newCursorPosition)
    }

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

    override fun takeSnapshot(): TextSnapshot? {
        if (!current()) return null
        val editor = Bridge.imeEditor(session, true) ?: return null
        val text = editor.surroundingText ?: return null
        val (_, _, composingStart, composingEnd) = Bridge.imeSelection(session) ?: return null
        val offset = editor.surroundingOffset
        val surrounding = SurroundingText(text, editor.anchor - offset, editor.head - offset, offset)
        val capsFlags = TextUtils.CAP_MODE_CHARACTERS or TextUtils.CAP_MODE_WORDS or TextUtils.CAP_MODE_SENTENCES
        val caps = TextUtils.getCapsMode(text, maxOf(editor.anchor, editor.head) - offset, capsFlags)
        return TextSnapshot(surrounding, composingStart, composingEnd, caps)
    }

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

    override fun requestCursorUpdates(cursorUpdateMode: Int): Boolean {
        val modes = InputConnection.CURSOR_UPDATE_IMMEDIATE or InputConnection.CURSOR_UPDATE_MONITOR
        val filters = InputConnection.CURSOR_UPDATE_FILTER_INSERTION_MARKER or
            (if (Build.VERSION.SDK_INT >= 33) InputConnection.CURSOR_UPDATE_FILTER_EDITOR_BOUNDS else 0)
        if (!current() || Build.VERSION.SDK_INT < 29 || (cursorUpdateMode and (modes or filters).inv()) != 0) return false
        cursorMode = cursorUpdateMode
        lastCursorAnchor = null
        if ((cursorMode and modes) != 0) view.requestFrame()
        return true
    }

    override fun requestCursorUpdates(cursorUpdateMode: Int, cursorUpdateFilter: Int) =
        requestCursorUpdates(cursorUpdateMode or cursorUpdateFilter)

    fun updateCursorAnchor() {
        val immediate = (cursorMode and InputConnection.CURSOR_UPDATE_IMMEDIATE) != 0
        val monitoring = (cursorMode and InputConnection.CURSOR_UPDATE_MONITOR) != 0
        if ((!immediate && !monitoring) || batches > 0 || !current()) return

        val insertion = (cursorMode and InputConnection.CURSOR_UPDATE_FILTER_INSERTION_MARKER) != 0
        val editor = (cursorMode and InputConnection.CURSOR_UPDATE_FILTER_EDITOR_BOUNDS) != 0
        val editorBounds = Build.VERSION.SDK_INT >= 33 && (editor || !insertion)
        val state = Bridge.imeAnchor(session, insertion || !editor, editorBounds) ?: return
        val matrix = Matrix().also(view::transformMatrixToGlobal)
        val builder = CursorAnchorInfo.Builder().setMatrix(matrix).setSelectionRange(state.anchor, state.head)
        state.composingText?.let { builder.setComposingText(state.composingStart, it) }

        val visible = Rect()
        val hasVisibleRegion = view.getLocalVisibleRect(visible)
        state.caret?.let { (left, top, _, bottom) ->
            val inside = hasVisibleRegion && left >= visible.left && left <= visible.right &&
                top < visible.bottom && bottom > visible.top
            val clipped = !inside || top < visible.top || bottom > visible.bottom
            val flags = (if (inside) CursorAnchorInfo.FLAG_HAS_VISIBLE_REGION else 0) or
                (if (clipped) CursorAnchorInfo.FLAG_HAS_INVISIBLE_REGION else 0)
            builder.setInsertionMarkerLocation(left, top, Float.NaN, bottom, flags)
        }
        state.editor?.let { (left, top, right, bottom) ->
            val bounds = RectF(left, top, right, bottom)
            if (!hasVisibleRegion || !bounds.intersect(RectF(visible))) bounds.setEmpty()
            builder.setEditorBoundsInfo(EditorBoundsInfo.Builder().setEditorBounds(bounds).build())
        }
        val info = builder.build()
        if (immediate || info != lastCursorAnchor) {
            view.inputManager().updateCursorAnchorInfo(view, info)
            lastCursorAnchor = info
        }
        cursorMode = cursorMode and InputConnection.CURSOR_UPDATE_IMMEDIATE.inv()
    }

    override fun sendKeyEvent(event: KeyEvent): Boolean =
        current() && !refreshTextContext() && view.dispatchKeyEvent(event)

    override fun performEditorAction(actionCode: Int): Boolean {
        val expected = imeAction
        if (!current() || expected == EditorInfo.IME_ACTION_NONE ||
            (actionCode != expected && actionCode != EditorInfo.IME_ACTION_UNSPECIFIED)) return false
        if (refreshTextContext()) return false
        val handled = Bridge.imePerformEditorAction(session, action)
        view.imeChanged()
        if (handled && expected == EditorInfo.IME_ACTION_DONE && current()) {
            view.windowToken?.let { view.inputManager().hideSoftInputFromWindow(it, 0) }
        }
        return handled
    }

    override fun performContextMenuAction(id: Int): Boolean =
        current() && !refreshTextContext() && view.performTextAction(session, id)

    override fun closeConnection() {
        val wasCurrent = owner.connection === this
        if (wasCurrent) owner.connection = null
        closed = true
        batches = 0
        extractedToken = null
        cursorMode = 0
        lastCursorAnchor = null
        if (wasCurrent && view.acceptsInput(owner)) {
            Bridge.imeEdit(session, expectedRevision(), 2, null, 0, 0)
            view.imeChanged()
        }
        super.closeConnection()
    }
}
