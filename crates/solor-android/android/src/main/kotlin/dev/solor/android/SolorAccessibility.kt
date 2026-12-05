package dev.solor.android

import android.content.Context
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider

internal class AndroidA11yNode(
    val virtualId: Int,
    val parentId: Int,
    val children: IntArray,
    val className: String,
    val text: String?,
    val contentDescription: String?,
    val hintText: String?,
    val stateDescription: String?,
    val viewIdResourceName: String?,
    val bounds: IntArray,
    val flags: Int,
    val extras: IntArray,
    val range: FloatArray?,
)

internal class SolorAccessibilityHost(private val view: SolorView) {
    private companion object {
        const val FLAG_ENABLED = 1 shl 0
        const val FLAG_CLICKABLE = 1 shl 1
        const val FLAG_FOCUSABLE = 1 shl 2
        const val FLAG_FOCUSED = 1 shl 3
        const val FLAG_CHECKABLE = 1 shl 4
        const val FLAG_CHECKED = 1 shl 5
        const val FLAG_SELECTED = 1 shl 6
        const val FLAG_PASSWORD = 1 shl 7
        const val FLAG_EDITABLE = 1 shl 8
        const val FLAG_MULTILINE = 1 shl 9
        const val FLAG_HEADING = 1 shl 10
        const val FLAG_SCROLLABLE = 1 shl 11
        const val FLAG_LIVE_POLITE = 1 shl 12
        const val FLAG_LIVE_ASSERTIVE = 1 shl 13
        const val FLAG_ACTION_SET_TEXT = 1 shl 14
        const val FLAG_ACTION_INCREMENT = 1 shl 15
        const val FLAG_ACTION_DECREMENT = 1 shl 16
        const val FLAG_ACTION_SET_PROGRESS = 1 shl 17
        const val FLAG_ACTION_EXPAND = 1 shl 18
        const val FLAG_ACTION_COLLAPSE = 1 shl 19
        const val FLAG_ACTION_SCROLL_INTO_VIEW = 1 shl 20
        const val FLAG_ACTION_SET_SELECTION = 1 shl 21
    }

    private val manager =
        view.context.getSystemService(Context.ACCESSIBILITY_SERVICE) as? AccessibilityManager
    private var enabled = false
    private var listening = false
    private var accessibilityFocusedId = AccessibilityNodeProvider.HOST_VIEW_ID
    private var hoveredId = AccessibilityNodeProvider.HOST_VIEW_ID
    private val screenLocation = IntArray(2)

    private val stateListener = AccessibilityManager.AccessibilityStateChangeListener { active ->
        updateEnabled(active || (manager?.isTouchExplorationEnabled == true))
    }
    private val touchListener =
        AccessibilityManager.TouchExplorationStateChangeListener { active ->
            updateEnabled(active || (manager?.isEnabled == true))
        }

    val provider: AccessibilityNodeProvider = object : AccessibilityNodeProvider() {
        override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? {
            if (!view.hasSession) return null
            ensureEnabled()
            if (virtualViewId == HOST_VIEW_ID) {
                return createHostNodeInfo()
            }
            val data = Bridge.a11yNode(virtualViewId) ?: return null
            return createVirtualNodeInfo(data)
        }

        override fun findFocus(focus: Int): AccessibilityNodeInfo? {
            if (!view.hasSession) return null
            ensureEnabled()
            val targetId = when (focus) {
                AccessibilityNodeInfo.FOCUS_ACCESSIBILITY -> accessibilityFocusedId
                AccessibilityNodeInfo.FOCUS_INPUT -> Bridge.a11yFocusedId()
                else -> AccessibilityNodeProvider.HOST_VIEW_ID
            }
            return if (targetId == AccessibilityNodeProvider.HOST_VIEW_ID || targetId <= 0) {
                null
            } else {
                createAccessibilityNodeInfo(targetId)
            }
        }

        override fun performAction(
            virtualViewId: Int,
            action: Int,
            arguments: Bundle?,
        ): Boolean {
            if (!view.hasSession) return false
            ensureEnabled()
            if (virtualViewId == AccessibilityNodeProvider.HOST_VIEW_ID) {
                return view.performAccessibilityAction(action, arguments)
            }
            when (action) {
                AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS -> {
                    if (accessibilityFocusedId == virtualViewId) return false
                    if (accessibilityFocusedId != AccessibilityNodeProvider.HOST_VIEW_ID) {
                        sendEventForNode(
                            AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                            accessibilityFocusedId,
                        )
                    }
                    accessibilityFocusedId = virtualViewId
                    view.invalidate()
                    sendEventForNode(
                        AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED,
                        virtualViewId,
                    )
                    Bridge.a11yPerformAction(
                        virtualViewId,
                        AccessibilityNodeInfo.AccessibilityAction.ACTION_SHOW_ON_SCREEN.id,
                        null,
                        0.0,
                        0,
                        0,
                    )
                    return true
                }
                AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS -> {
                    if (accessibilityFocusedId != virtualViewId) return false
                    accessibilityFocusedId = AccessibilityNodeProvider.HOST_VIEW_ID
                    view.invalidate()
                    sendEventForNode(
                        AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED,
                        virtualViewId,
                    )
                    return true
                }
            }

            val text = arguments
                ?.getCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE)
                ?.toString()
            val progress = arguments
                ?.getFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, Float.NaN)
                ?.toDouble()
                ?: Double.NaN
            val selStart = arguments
                ?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, -1)
                ?: -1
            val selEnd = arguments
                ?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, -1)
                ?: -1

            val handled = Bridge.a11yPerformAction(
                virtualViewId,
                action,
                text,
                progress,
                selStart,
                selEnd,
            )
            if (handled) {
                if (action == AccessibilityNodeInfo.ACTION_CLICK) {
                    sendEventForNode(AccessibilityEvent.TYPE_VIEW_CLICKED, virtualViewId)
                }
                view.requestFrame()
                syncEvents()
            }
            return handled
        }
    }

    fun resume() {
        val mgr = manager ?: return
        if (!listening) {
            mgr.addAccessibilityStateChangeListener(stateListener)
            mgr.addTouchExplorationStateChangeListener(touchListener)
            listening = true
        }
        updateEnabled(mgr.isEnabled || mgr.isTouchExplorationEnabled)
    }

    fun pause() {
        val mgr = manager ?: return
        if (listening) {
            mgr.removeAccessibilityStateChangeListener(stateListener)
            mgr.removeTouchExplorationStateChangeListener(touchListener)
            listening = false
        }
    }

    fun dispose() {
        pause()
        accessibilityFocusedId = AccessibilityNodeProvider.HOST_VIEW_ID
        hoveredId = AccessibilityNodeProvider.HOST_VIEW_ID
        if (enabled && view.hasSession) {
            Bridge.a11ySetEnabled(false)
        }
        enabled = false
    }

    fun dispatchHoverEvent(event: MotionEvent): Boolean {
        val mgr = manager ?: return false
        if (!view.hasSession || !mgr.isTouchExplorationEnabled) return false
        ensureEnabled()
        return when (event.actionMasked) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                val hit = Bridge.a11yHitTest(event.x, event.y)
                updateHoveredNode(hit)
                hit > 0
            }
            MotionEvent.ACTION_HOVER_EXIT -> {
                val hit = Bridge.a11yHitTest(event.x, event.y)
                updateHoveredNode(
                    if (hit > 0) AccessibilityNodeProvider.HOST_VIEW_ID else hit,
                )
                true
            }
            else -> false
        }
    }

    fun syncEvents() {
        if (!enabled || !view.hasSession) return
        val packed = Bridge.a11yDrainEvents()
        var index = 0
        while (index + 1 < packed.size) {
            val eventType = packed[index]
            val virtualId = packed[index + 1]
            index += 2
            sendEventForNode(eventType, virtualId)
        }
    }

    private fun ensureEnabled() {
        if (!enabled && view.hasSession) {
            updateEnabled(true)
        }
    }

    private fun updateEnabled(active: Boolean) {
        if (enabled == active) return
        enabled = active
        accessibilityFocusedId = AccessibilityNodeProvider.HOST_VIEW_ID
        hoveredId = AccessibilityNodeProvider.HOST_VIEW_ID
        if (view.hasSession) {
            Bridge.a11ySetEnabled(active)
            syncEvents()
            if (active) view.requestFrame()
        }
    }

    private fun updateHoveredNode(nextId: Int) {
        if (hoveredId == nextId) return
        if (hoveredId > 0) {
            sendEventForNode(AccessibilityEvent.TYPE_VIEW_HOVER_EXIT, hoveredId)
        }
        hoveredId = nextId
        if (nextId > 0) {
            sendEventForNode(AccessibilityEvent.TYPE_VIEW_HOVER_ENTER, nextId)
        }
    }

    @Suppress("DEPRECATION")
    private fun createHostNodeInfo(): AccessibilityNodeInfo {
        val info = AccessibilityNodeInfo.obtain(view)
        view.onInitializeAccessibilityNodeInfo(info)
        info.className = SolorView::class.java.name
        info.packageName = view.context.packageName
        val rootId = Bridge.a11yRootId()
        if (rootId > 0) {
            info.addChild(view, rootId)
        }
        return info
    }

    @Suppress("DEPRECATION")
    private fun createVirtualNodeInfo(data: AndroidA11yNode): AccessibilityNodeInfo {
        val info = AccessibilityNodeInfo.obtain(view, data.virtualId)
        info.setSource(view, data.virtualId)
        if (data.parentId > 0) {
            info.setParent(view, data.parentId)
        } else {
            info.setParent(view)
        }
        for (childId in data.children) {
            if (childId > 0) info.addChild(view, childId)
        }

        info.packageName = view.context.packageName
        info.className = data.className
        info.text = data.text
        info.contentDescription = data.contentDescription
        info.hintText = data.hintText
        if (Build.VERSION.SDK_INT >= 30) {
            info.stateDescription = data.stateDescription
        }
        info.viewIdResourceName = data.viewIdResourceName

        val bounds = Rect(data.bounds[0], data.bounds[1], data.bounds[2], data.bounds[3])
        info.setBoundsInParent(bounds)
        view.getLocationOnScreen(screenLocation)
        val screenBounds = Rect(bounds)
        screenBounds.offset(screenLocation[0], screenLocation[1])
        info.setBoundsInScreen(screenBounds)
        info.isVisibleToUser = view.isShown && !bounds.isEmpty

        val flags = data.flags
        info.isEnabled = (flags and FLAG_ENABLED) != 0
        info.isClickable = (flags and FLAG_CLICKABLE) != 0
        info.isFocusable = (flags and FLAG_FOCUSABLE) != 0
        info.isFocused = (flags and FLAG_FOCUSED) != 0
        info.isCheckable = (flags and FLAG_CHECKABLE) != 0
        info.isChecked = (flags and FLAG_CHECKED) != 0
        info.isSelected = (flags and FLAG_SELECTED) != 0
        info.isPassword = (flags and FLAG_PASSWORD) != 0
        info.isEditable = (flags and FLAG_EDITABLE) != 0
        info.isMultiLine = (flags and FLAG_MULTILINE) != 0
        info.isScrollable = (flags and FLAG_SCROLLABLE) != 0
        if (Build.VERSION.SDK_INT >= 28) {
            info.isHeading = (flags and FLAG_HEADING) != 0
        }
        info.isAccessibilityFocused = accessibilityFocusedId == data.virtualId

        info.liveRegion = when {
            (flags and FLAG_LIVE_ASSERTIVE) != 0 -> View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE
            (flags and FLAG_LIVE_POLITE) != 0 -> View.ACCESSIBILITY_LIVE_REGION_POLITE
            else -> View.ACCESSIBILITY_LIVE_REGION_NONE
        }

        val labelledBy = data.extras[0]
        if (labelledBy > 0) info.setLabeledBy(view, labelledBy)

        val rowCount = data.extras[1]
        val colCount = data.extras[2]
        if (rowCount >= 0 || colCount >= 0) {
            info.collectionInfo = AccessibilityNodeInfo.CollectionInfo.obtain(
                if (rowCount >= 0) rowCount else 0,
                if (colCount >= 0) colCount else 1,
                false,
            )
        }
        val rowIndex = data.extras[3]
        val colIndex = data.extras[4]
        if (rowIndex >= 0 || colIndex >= 0) {
            info.collectionItemInfo = AccessibilityNodeInfo.CollectionItemInfo.obtain(
                if (rowIndex >= 0) rowIndex else 0,
                1,
                if (colIndex >= 0) colIndex else 0,
                1,
                false,
            )
        }

        val selStart = data.extras[5]
        val selEnd = data.extras[6]
        if (selStart >= 0 && selEnd >= 0 && (flags and FLAG_PASSWORD) == 0) {
            info.setTextSelection(selStart, selEnd)
        }

        data.range?.let { range ->
            if (range.size == 3 && range[1] >= range[0]) {
                info.rangeInfo = AccessibilityNodeInfo.RangeInfo.obtain(
                    AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT,
                    range[0],
                    range[1],
                    range[2],
                )
            }
        }

        if (accessibilityFocusedId == data.virtualId) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLEAR_ACCESSIBILITY_FOCUS)
        } else {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_ACCESSIBILITY_FOCUS)
        }
        if ((flags and FLAG_CLICKABLE) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK)
        }
        if ((flags and FLAG_FOCUSABLE) != 0) {
            info.addAction(
                if (info.isFocused) {
                    AccessibilityNodeInfo.AccessibilityAction.ACTION_CLEAR_FOCUS
                } else {
                    AccessibilityNodeInfo.AccessibilityAction.ACTION_FOCUS
                },
            )
        }
        if ((flags and FLAG_ACTION_SET_TEXT) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
        }
        if ((flags and FLAG_ACTION_SET_SELECTION) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_SELECTION)
        }
        if ((flags and FLAG_ACTION_INCREMENT) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD)
        }
        if ((flags and FLAG_ACTION_DECREMENT) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD)
        }
        if ((flags and FLAG_ACTION_SET_PROGRESS) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS)
        }
        if ((flags and FLAG_ACTION_EXPAND) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND)
        }
        if ((flags and FLAG_ACTION_COLLAPSE) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE)
        }
        if ((flags and FLAG_ACTION_SCROLL_INTO_VIEW) != 0) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SHOW_ON_SCREEN)
        }

        return info
    }

    @Suppress("DEPRECATION")
    private fun sendEventForNode(eventType: Int, virtualId: Int) {
        val mgr = manager ?: return
        if (!mgr.isEnabled || !view.isShown) return
        val parent = view.parent ?: return
        val event = AccessibilityEvent.obtain(eventType)
        event.packageName = view.context.packageName
        event.isEnabled = true
        if (virtualId > 0) {
            val node = if (view.hasSession) Bridge.a11yNode(virtualId) else null
            event.className = node?.className ?: view.javaClass.name
            if (node != null) {
                node.contentDescription?.let { event.contentDescription = it }
                node.text?.let { event.text.add(it) }
                event.isEnabled = (node.flags and FLAG_ENABLED) != 0
            }
            event.setSource(view, virtualId)
        } else {
            event.className = view.javaClass.name
            event.setSource(view)
        }
        parent.requestSendAccessibilityEvent(view, event)
    }
}
