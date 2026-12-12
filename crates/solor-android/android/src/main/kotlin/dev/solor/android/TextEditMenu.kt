package dev.solor.android

import android.content.ClipDescription
import android.content.ClipboardManager
import android.graphics.Rect
import android.graphics.RectF
import android.os.Build
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import kotlin.math.ceil
import kotlin.math.floor

internal class TextEditMenu(private val view: SolorView) : ActionMode.Callback2() {
    private var session = 0L
    private var mode: ActionMode? = null
    private var unregisterBack: (() -> Unit)? = null
    private var dragging = false
    private var readOnly = false
    private var hasSelection = false
    private var canSelectAll = false
    private var canPaste = false
    private val content = Rect()
    private val nextContent = Rect()
    private val clipboardChanged = ClipboardManager.OnPrimaryClipChangedListener {
        if (session != 0L && refreshClipboard()) {
            val current = mode
            if (!hasActions()) finishMode()
            else if (current != null) current.invalidate()
            else view.requestFrame()
        }
    }

    fun open(session: Long) {
        if (this.session == session) return
        close()
        this.session = session
        view.clipboard.addPrimaryClipChangedListener(clipboardChanged)
        refreshClipboard()
    }

    fun close() {
        if (session == 0L) return
        session = 0L
        view.clipboard.removePrimaryClipChangedListener(clipboardChanged)
        hasSelection = false
        readOnly = false
        canSelectAll = false
        content.setEmpty()
        finishMode()
    }

    private fun finishMode() {
        val closing = mode
        mode = null
        unregisterBack?.invoke()
        unregisterBack = null
        closing?.finish()
    }

    fun isShowing() = mode != null

    fun setDragging(dragging: Boolean) {
        this.dragging = dragging
        if (dragging) finishMode()
    }

    fun update(state: AndroidTextHandles, editor: RectF?) {
        if (session == 0L || dragging) return
        val selection = state.direction != 0
        val ro = state.readOnly
        val selectAll = state.hasText && !state.allSelected
        val actionsChanged = selection != hasSelection || selectAll != canSelectAll || ro != readOnly
        hasSelection = selection
        readOnly = ro
        canSelectAll = selectAll
        if (editor == null || !hasActions()) {
            finishMode()
            return
        }

        nextContent.setEmpty()
        state.anchor?.let { includeVisibleEndpoint(it, editor) }
        state.head?.let { includeVisibleEndpoint(it, editor) }
        if (nextContent.isEmpty) nextContent.cover(editor)
        val moved = nextContent != content
        if (moved) content.set(nextContent)
        val current = mode
        if (current == null) {
            mode = view.startActionMode(this, ActionMode.TYPE_FLOATING)
            if (mode == null) close()
            else registerBack()
        } else {
            if (actionsChanged) current.invalidate()
            if (moved) current.invalidateContentRect()
        }
    }

    private fun registerBack() {
        if (Build.VERSION.SDK_INT < 33) return
        val dispatcher = view.findOnBackInvokedDispatcher() ?: return
        val callback = OnBackInvokedCallback { view.dismissTextEditMenu() }
        dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
        unregisterBack = { dispatcher.unregisterOnBackInvokedCallback(callback) }
    }

    private fun refreshClipboard(): Boolean {
        val clip = view.clipboard.primaryClipDescription
        val paste = clip?.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) == true ||
            clip?.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML) == true
        if (paste == canPaste) return false
        canPaste = paste
        return true
    }

    private fun hasActions() = if (readOnly) hasSelection else (hasSelection || canSelectAll || canPaste)

    private fun includeVisibleEndpoint(edges: FloatArray, editor: RectF) {
        val (left, top, right, bottom) = edges
        val rect = RectF(left, top, right, bottom)
        if (rect.intersect(editor)) {
            nextContent.union(floor(rect.left).toInt(), floor(rect.top).toInt(),
                ceil(rect.right).toInt(), ceil(rect.bottom).toInt())
        }
    }

    private fun Rect.cover(rect: RectF) = set(floor(rect.left).toInt(), floor(rect.top).toInt(),
        ceil(rect.right).toInt(), ceil(rect.bottom).toInt())

    override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean = populate(menu)

    override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean = populate(menu)

    private fun populate(menu: Menu): Boolean {
        menu.clear()
        fun item(id: Int, title: Int) {
            menu.add(Menu.NONE, id, Menu.NONE, title).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
        }
        if (hasSelection) {
            if (!readOnly) item(android.R.id.cut, android.R.string.cut)
            item(android.R.id.copy, android.R.string.copy)
        }
        if (!readOnly && canPaste) item(android.R.id.paste, android.R.string.paste)
        if (canSelectAll) item(android.R.id.selectAll, android.R.string.selectAll)
        return hasActions()
    }

    override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) = outRect.set(content)

    override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean =
        this.mode === mode && view.performTextAction(session, item.itemId)

    override fun onDestroyActionMode(mode: ActionMode) {
        if (this.mode !== mode) return
        this.mode = null
        view.closeTextEditing()
    }
}
