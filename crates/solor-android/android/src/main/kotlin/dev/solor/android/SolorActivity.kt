package dev.solor.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.fonts.SystemFonts
import android.graphics.text.TextRunShaper
import android.icu.lang.UScript
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.util.Xml
import android.view.Choreographer
import android.view.DragEvent
import android.view.HapticFeedbackConstants
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.PointerIcon
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewConfiguration
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.view.WindowInsets
import java.io.File
import java.util.Locale
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs
import org.xmlpull.v1.XmlPullParser

private const val IDLE_TRIM_DELAY_MS = 3_000L

internal object Bridge {
    init { System.loadLibrary("solor_app") }

    @JvmStatic external fun attach(
        view: SolorView, surface: Surface, width: Int, height: Int, density: Float,
        insets: IntArray?, foreground: Boolean,
    )
    @JvmStatic external fun detachSurface()
    @JvmStatic external fun saveInstanceState(state: Bundle)
    @JvmStatic external fun destroy()
    @JvmStatic external fun active(active: Boolean)
    @JvmStatic external fun appForegroundChanged(foreground: Boolean)
    @JvmStatic external fun colorSchemeChanged(scheme: Int)
    @JvmStatic external fun accentColorChanged(argb: Int)
    @JvmStatic external fun trimIdle()
    @JvmStatic external fun trimMemory(level: Int)
    @JvmStatic external fun thermalStatusChanged(status: Int)
    @JvmStatic external fun audioOutputsChanged()
    @JvmStatic external fun bleComplete(token: Long, result: Any?, error: String?)
    @JvmStatic external fun bleDisconnected(connection: Long)
    @JvmStatic external fun bleNotification(connection: Long, characteristic: Int, value: ByteArray)
    @JvmStatic external fun usbDevicesChanged()
    @JvmStatic external fun usbDetached(attachment: Long)
    @JvmStatic external fun usbPermissionResult(token: Int, granted: Boolean, error: String?)
    @JvmStatic external fun animationScaleChanged(scale: Float)
    @JvmStatic external fun fontScaleChanged()
    @JvmStatic external fun audioState(id: Long, state: Int, position: Long, duration: Long, seekable: Boolean, seekCompleted: Boolean, suspended: Boolean, error: String?)
    @JvmStatic external fun videoFrame(id: Long, width: Int, height: Int, position: Long, live: Boolean, pixels: ByteArray?)
    @JvmStatic external fun hasNativeVideo(): Boolean
    @JvmStatic external fun hasNotifications(): Boolean
    @JvmStatic external fun notificationEvent(channel: String, id: String, action: String?, dismissed: Boolean)
    @JvmStatic external fun notificationReply(channel: String, id: String, action: String, text: String): Boolean
    @JvmStatic external fun hasSharing(): Boolean
    @JvmStatic external fun receiveShare(text: String?, mimeType: String?, files: Array<AndroidDocument>)
    @JvmStatic external fun receiveUrl(url: String)
    @JvmStatic external fun audioMetadata(id: Long, title: String?, artist: String?, album: String?, cover: ByteArray?)
    @JvmStatic external fun mediaNotificationCommand(id: Long, action: Int, position: Long, rate: Float)
    @JvmStatic external fun windowInsetsChanged(density: Float, insets: IntArray)
    @JvmStatic external fun fullscreenChanged(fullscreen: Boolean)
    const val POLL_CLOSED = 0
    const val POLL_REDRAW = 2
    @JvmStatic external fun poll(): Int
    @JvmStatic external fun draw(timestamp: Long): Long
    @JvmStatic external fun touch(action: Int, id: Int, x: Float, y: Float, timestamp: Long)
    @JvmStatic external fun mouse(action: Int, device: Int, buttons: Int, modifiers: Int, x: Float, y: Float, scrollX: Float, scrollY: Float)
    @JvmStatic external fun key(
        name: String?, character: Int, scanCode: Int, modifiers: Int, down: Boolean, repeat: Boolean
    ): Boolean
    @JvmStatic external fun imeSession(): Long
    @JvmStatic external fun imeHit(x: Float, y: Float): Boolean
    @JvmStatic external fun textSelectionSession(): Long
    @JvmStatic external fun textSelectionHit(x: Float, y: Float): Boolean
    @JvmStatic external fun imeSelection(session: Long): IntArray?
    @JvmStatic external fun imeTextRevision(session: Long): Long
    @JvmStatic external fun imeEditor(session: Long, includeText: Boolean): AndroidImeEditor?
    @JvmStatic external fun imePerformEditorAction(session: Long, action: Int): Boolean
    @JvmStatic external fun imeAnchor(session: Long, insertion: Boolean, editor: Boolean): AndroidImeAnchor?
    @JvmStatic external fun imeHandles(session: Long): AndroidTextHandles?
    @JvmStatic external fun imeSelectAt(session: Long, x: Float, y: Float, operation: Int): Boolean
    @JvmStatic external fun imeScroll(session: Long, x: Float, y: Float): Boolean
    @JvmStatic external fun imeTextAction(session: Long, operation: Int): Boolean
    @JvmStatic external fun imeContext(session: Long, before: Int, after: Int): AndroidImeContext?
    @JvmStatic external fun imeEdit(session: Long, expectedRevision: Long, operation: Int, text: String?, a: Int, b: Int): Long
    @JvmStatic external fun imeReplaceText(session: Long, expectedRevision: Long, start: Int, end: Int, text: String, cursor: Int): Long
    @JvmStatic external fun a11ySetEnabled(enabled: Boolean)
    @JvmStatic external fun a11yRootId(): Int
    @JvmStatic external fun a11yNode(virtualId: Int): AndroidA11yNode?
    @JvmStatic external fun a11yFocusedId(): Int
    @JvmStatic external fun a11yHitTest(x: Float, y: Float): Int
    @JvmStatic external fun a11yPerformAction(virtualId: Int, action: Int, text: String?, num: Double, arg1: Int, arg2: Int): Boolean
    @JvmStatic external fun a11yDrainEvents(): IntArray
    @JvmStatic external fun back(phase: Int, edge: Int, progress: Float): Boolean
    @JvmStatic external fun fileDrag(inside: Boolean, x: Float, y: Float): Boolean
    @JvmStatic external fun dropFiles(files: Array<AndroidDocument>): Boolean
    @JvmStatic external fun filePickerResult(token: Long, documents: Array<out Any>?, error: String?)
    @JvmStatic external fun permissionResult(code: Int, statuses: IntArray?, error: String?)
}

open class SolorActivity : Activity() {
    private var restoredState: Bundle? = null
    private lateinit var view: SolorView
    private var fullscreenHost: FullscreenHost? = null
    private var systemBarHost: SystemBarHost? = null
    private var windowInsetsHost: WindowInsetsHost? = null
    internal val systemNotifications by lazy { SystemNotifications(this) }
    internal val filePicker = FilePicker(this)
    internal val runtimePermissions = RuntimePermissions(this)
    internal val appIconHost = AppIconHost(this)
    internal lateinit var audioPlaybackHost: AudioPlaybackHost
        private set
    private lateinit var mediaNotificationHost: MediaNotificationHost
    private var videoLayers: VideoLayers? = null
    private val pendingOpenRequests = ArrayDeque<() -> Unit>()
    internal var inForeground = false
        private set

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        restoredState = state?.getBundle("dev.solor.ui")
        audioPlaybackHost = AudioPlaybackHost(applicationContext)
        mediaNotificationHost = MediaNotificationHost(applicationContext, audioPlaybackHost)
        view = SolorView(this)
        val container = FrameLayout(this)
        if (Bridge.hasNativeVideo()) {
            view.setZOrderMediaOverlay(true)
            videoLayers = VideoLayers(container, view, audioPlaybackHost)
        }
        container.addView(view, FrameLayout.LayoutParams(-1, -1))
        if (Build.VERSION.SDK_INT >= 30) {
            @Suppress("DEPRECATION")
            window.setDecorFitsSystemWindows(false)
            val fullscreen = FullscreenHost(container, view::reportFullscreen)
            val systemBars = SystemBarHost(container)
            val windowInsets = WindowInsetsHost(
                window,
                container,
                view::reportInsets,
                view::reportSystemGestureEdges,
            )
            fullscreenHost = fullscreen
            systemBarHost = systemBars
            windowInsetsHost = windowInsets
            container.setOnApplyWindowInsetsListener { _, insets ->
                windowInsets.apply(insets)
                systemBars.apply()
                fullscreen.onInsets(insets)
                insets
            }
        }
        if (state == null) receiveOpenRequest(intent)
        setContentView(container)
        view.requestFocus()
    }

    @Suppress("unused") // Called from Rust.
    fun takeSavedState(key: String): ByteArray? {
        val state = restoredState ?: return null
        val bytes = state.getByteArray(key) ?: return null
        state.remove(key)
        return bytes
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        // A second recreation can happen before the first surface or a lazy page mounts.
        val state = restoredState?.let { Bundle(it) } ?: Bundle()
        if (view.hasSession) Bridge.saveInstanceState(state)
        if (!state.isEmpty) outState.putBundle("dev.solor.ui", state)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receiveOpenRequest(intent)
    }

    private fun receiveOpenRequest(intent: Intent?) {
        when (intent?.action) {
            SystemNotifications.OPEN -> if (Bridge.hasNotifications()) systemNotifications.receive(intent, ::deliverOpenRequest)
            Intent.ACTION_VIEW -> {
                val uri = intent.data ?: return
                if (uri.scheme.isNullOrEmpty()) return
                val url = uri.toString()
                deliverOpenRequest { Bridge.receiveUrl(url) }
            }
            Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE -> {
                if (!Bridge.hasSharing()) return
                val share = IncomingShare.read(intent, contentResolver) ?: return
                deliverOpenRequest(share::deliver)
            }
        }
    }

    private fun deliverOpenRequest(deliver: () -> Unit) {
        if (view.hasSession) deliver() else pendingOpenRequests.addLast(deliver)
    }

    internal fun deliverPendingOpenRequests() {
        while (pendingOpenRequests.isNotEmpty()) pendingOpenRequests.removeFirst().invoke()
    }

    override fun onStart() {
        super.onStart()
        audioPlaybackHost.start()
        setForeground(true)
    }

    override fun onResume() {
        super.onResume()
        view.resume()
    }

    internal fun setFullscreen(enabled: Boolean): Boolean =
        fullscreenHost?.setEnabled(enabled) ?: false

    internal fun setSystemBarAppearance(status: Int, navigation: Int): Boolean =
        systemBarHost?.setAppearance(status, navigation) ?: false

    internal fun useApplicationInsets(): Boolean {
        val host = windowInsetsHost ?: return false
        host.useApplicationInsets()
        return true
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        systemBarHost?.apply()
        view.refreshInsets()
    }

    override fun onPause() {
        view.pause()
        super.onPause()
    }

    override fun onStop() {
        audioPlaybackHost.stop()
        setForeground(false)
        appIconHost.applyPending()
        super.onStop()
    }

    private fun setForeground(foreground: Boolean) {
        inForeground = foreground
        if (view.hasSession) Bridge.appForegroundChanged(foreground)
    }

    override fun onDestroy() {
        appIconHost.applyPending()
        runtimePermissions.close()
        mediaNotificationHost.close()
        videoLayers?.close()
        videoLayers = null
        audioPlaybackHost.close()
        view.dispose()
        super.onDestroy()
    }

    @Suppress("unused") // Called from Rust.
    @JvmName("openMediaNotification")
    internal fun openMediaNotification(id: Long, name: String, background: Boolean): MediaNotification? =
        mediaNotificationHost.open(id, name, background)

    internal fun syncVideoLayers(rectangles: LongArray, fallback: LongArray): LongArray =
        videoLayers?.sync(rectangles, fallback) ?: LongArray(0)

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (!filePicker.complete(requestCode, resultCode, data)) {
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (!runtimePermissions.complete(requestCode, permissions, grantResults)) {
            super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        }
    }

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        if (!view.handleBack()) super.onBackPressed()
    }
}

internal class SolorView(private val activity: SolorActivity) : SurfaceView(activity), SurfaceHolder.Callback {
    private val resourceMonitor = ResourceMonitor(activity.applicationContext)
    private var audioRoutes: AudioRoutes? = null
    private val bluetoothLe = lazy { BluetoothLe(activity.applicationContext) }
    private val usb = lazy { UsbHost(activity.applicationContext) }
    @Suppress("unused") // Called from Rust.
    fun audioPlaybackHost(): AudioPlaybackHost = activity.audioPlaybackHost

    @Suppress("unused") // Called from Rust.
    fun syncVideoLayers(rectangles: LongArray, fallback: LongArray): LongArray =
        activity.syncVideoLayers(rectangles, fallback)

    private val handler = Handler(Looper.getMainLooper())
    private var nativeViews: NativeViews? = null
    private val choreographer = Choreographer.getInstance()
    private enum class Wake { TASKS, REDRAW }
    private val wakeQueued = AtomicReference<Wake?>()
    private val screenOrientation = ScreenOrientationHost(activity)
    private val motionPreferences = MotionPreferences(activity.applicationContext.contentResolver, handler, ::reportAnimationScale)
    private val contacts = mutableSetOf<Int>()
    private var resumed = false
    private val systemBack = SystemBack(activity, this)
    private var backEnabled = false
    private var pendingFullscreen: Boolean? = null
    private var pendingAnimationScale: Float? = null
    private var fontScale = resources.configuration.fontScale
    private var latestInsets: IntArray? = null
    private var insetsDirty = false
    private var waitingForInsetLayout = false
    private var attached = false
    private enum class FrameRequest { IDLE, RESERVED, ONCE, CONTINUOUS }
    private var queued = FrameRequest.IDLE
    private var editorSession: EditorSession? = null
    private val imeSession get() = editorSession?.token ?: 0L
    private var readonlySelectionSession = 0L
    private val inputConnection get() = editorSession?.connection
    private var pendingKeyboard: Boolean? = null
    private val selectionHandles = TextSelectionHandles(this)
    private val textEditMenu = TextEditMenu(this)
    private val accessibility = SolorAccessibilityHost(this)
    private var imeSelectionDirty = false
    private val viewConfiguration = ViewConfiguration.get(activity)
    private val mouse = MouseInput(viewConfiguration)
    private val touchSlop = viewConfiguration.scaledTouchSlop
    private val edgeArbiter = EdgeGestureArbiter(handler, touchSlop, ::flushPendingEdgeDown)
    private var tap = false
    private var longPressed = false
    private var tapX = 0f
    private var tapY = 0f
    @Volatile private var disposed = false
    var hasSession = false
        private set

    private val delayedFrame = Runnable { requestFrame() }
    private val idleTrim = Runnable { Bridge.trimIdle() }
    private val longPress = Runnable {
        val active = activeSelectionSession()
        if (!tap || active == 0L || !canAcceptIme() ||
            !selectionHandles.selectWord(active, tapX, tapY)) return@Runnable
        longPressed = true
        cancelTouches()
        selectionHandles.open(active)
        openTextEditMenu(active)
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        selectionChanged()
    }
    private val frame = Choreographer.FrameCallback { timestamp ->
        val continuous = queued == FrameRequest.CONTINUOUS
        queued = FrameRequest.IDLE
        if (resumed && attached && !disposed) {
            if (waitingForInsetLayout && (isLayoutRequested || (parent as? View)?.isLayoutRequested == true)) {
                requestFrame()
                return@FrameCallback
            }
            waitingForInsetLayout = false
            // Submitting a buffer can block past the next vsync request deadline.
            if (continuous) queueFrame(FrameRequest.RESERVED)
            selectionHandles.beforeFrame(timestamp)
            val requested = Bridge.draw(timestamp)
            nativeViews?.applyPlacements()
            val delay = if (requested < -1L) {
                // Register between display ticks so timer jitter doesn't skip the target vsync.
                val interval = display?.refreshRate?.takeIf { it > 0f }?.let { 1000.0 / it }
                if (interval != null && -requested > interval) {
                    (-requested - interval / 2).toLong()
                } else 0L
            } else requested
            val updateSelection = imeSelectionDirty
            imeSelectionDirty = false
            syncIme(updateSelection = updateSelection)
            accessibility.syncEvents()
            inputConnection?.updateCursorAnchor()
            selectionHandles.update()?.let { textEditMenu.update(it, selectionHandles.editorBounds()) }
            if (delay == 0L || selectionHandles.needsScrollFrame()) {
                queueFrame(FrameRequest.CONTINUOUS)
            } else {
                if (queued == FrameRequest.RESERVED) stopFrames()
                if (queued == FrameRequest.IDLE) {
                    if (delay > 0L) handler.postDelayed(delayedFrame, delay)
                    if (delay < 0L || delay > IDLE_TRIM_DELAY_MS) {
                        handler.postDelayed(idleTrim, IDLE_TRIM_DELAY_MS)
                    }
                }
            }
        }
    }

    init {
        isFocusableInTouchMode = true
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        holder.setFormat(PixelFormat.RGBA_8888)
        holder.addCallback(this)
    }

    override fun getAccessibilityNodeProvider(): android.view.accessibility.AccessibilityNodeProvider =
        accessibility.provider

    override fun dispatchHoverEvent(event: MotionEvent): Boolean =
        if (accessibility.dispatchHoverEvent(event)) true else super.dispatchHoverEvent(event)

    fun wake() {
        if (disposed || wakeQueued.getAndSet(Wake.REDRAW) != null) return
        postWake()
    }

    @Suppress("unused") // Called from Rust.
    fun wakeTasks() {
        if (disposed || !wakeQueued.compareAndSet(null, Wake.TASKS)) return
        postWake()
    }

    private fun postWake() {
        handler.post {
            val redraw = wakeQueued.getAndSet(null) == Wake.REDRAW
            if (hasSession && !disposed) {
                val fullscreen = pendingFullscreen
                pendingFullscreen = null
                fullscreen?.let(Bridge::fullscreenChanged)
                pendingAnimationScale?.let(Bridge::animationScaleChanged)
                pendingAnimationScale = null
                if (insetsDirty) {
                    insetsDirty = false
                    latestInsets?.let { Bridge.windowInsetsChanged(resources.displayMetrics.density, it) }
                }
                val result = Bridge.poll()
                if (result != Bridge.POLL_CLOSED) {
                    screenOrientation.applyPending()
                    syncIme(updateSelection = true)
                    accessibility.syncEvents()
                    if (redraw || result == Bridge.POLL_REDRAW) requestFrame()
                } else activity.finish()
            }
        }
    }

    fun updateTitle(title: String) { activity.title = title }

    fun animationScale(): Float = motionPreferences.scale

    fun scaledFontSize(size: Float): Float {
        val metrics = resources.displayMetrics
        return TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, size, metrics) / metrics.density
    }

    fun colorSchemePreference(): Int =
        when (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) {
            Configuration.UI_MODE_NIGHT_NO -> 1
            Configuration.UI_MODE_NIGHT_YES -> 2
            else -> 0
        }

    fun systemAccentColor(): Int =
        if (Build.VERSION.SDK_INT >= 31) {
            runCatching { context.getColor(android.R.color.system_accent1_500) }.getOrDefault(0)
        } else {
            0
        }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (fontScale != newConfig.fontScale) {
            fontScale = newConfig.fontScale
            if (hasSession) {
                Bridge.fontScaleChanged()
                wakeTasks()
            }
        }
        if (hasSession) {
            Bridge.colorSchemeChanged(colorSchemePreference())
            Bridge.accentColorChanged(systemAccentColor())
        }
    }

    fun thermalStatus(): Int = resourceMonitor.thermalStatus

    private fun audioRoutes(): AudioRoutes {
        if (Build.VERSION.SDK_INT < 30) throw UnsupportedOperationException("Audio routing requires Android 11")
        return audioRoutes ?: AudioRoutes(activity).also { audioRoutes = it }
    }

    fun audioOutputSnapshot(): AudioOutputSnapshot = audioRoutes().snapshot()
    fun selectAudioOutput(id: String) = audioRoutes().select(id)
    fun bluetoothLeHost(): BluetoothLe = bluetoothLe.value
    fun usbHost(): UsbHost = usb.value

    private fun reportAnimationScale(scale: Float) {
        pendingAnimationScale = scale
        wake()
    }

    fun setFullscreen(enabled: Boolean): Boolean =
        !disposed && !activity.isFinishing && activity.setFullscreen(enabled)

    fun setSystemBarAppearance(status: Int, navigation: Int): Boolean =
        !disposed && !activity.isFinishing && activity.setSystemBarAppearance(status, navigation)

    fun requestScreenOrientation(code: Int): Boolean {
        if (disposed || activity.isFinishing || !screenOrientation.request(code)) return false
        wake()
        return true
    }

    fun performSolorHapticFeedback(code: Int): Boolean {
        if (!resumed || !attached || disposed || !hasWindowFocus() || !isShown) return false
        val feedback = HapticFeedback.fromCode(code, Build.VERSION.SDK_INT) ?: return false
        return performHapticFeedback(feedback.constant)
    }

    fun useApplicationInsets(): Boolean {
        if (disposed || !activity.useApplicationInsets()) return false
        waitingForInsetLayout = true
        return true
    }

    fun reportFullscreen(fullscreen: Boolean) {
        pendingFullscreen = fullscreen
        wake()
    }

    fun reportInsets(insets: IntArray) {
        if (latestInsets.contentEquals(insets)) return
        latestInsets = insets
        refreshInsets()
    }

    internal fun reportSystemGestureEdges(left: Int, right: Int) {
        edgeArbiter.updateEdges(left, right)
    }

    internal fun cancelPendingEdgeTouch() {
        edgeArbiter.cancel()
    }

    fun refreshInsets() {
        if (latestInsets == null) return
        insetsDirty = true
        wake()
    }

    fun updatePointerIcon(type: Int) {
        pointerIcon = if (type == PointerIcon.TYPE_ARROW) null else PointerIcon.getSystemIcon(context, type)
    }

    private fun imeVisible() = Build.VERSION.SDK_INT >= 30 &&
        rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true

    internal fun canPreviewBack() = !imeVisible() && !textEditMenu.isShowing()

    internal fun handleBack(): Boolean {
        if (!hasSession) return false
        if (dismissTextEditMenu()) {
            systemBack.cancel()
            return true
        }
        if (imeVisible()) {
            systemBack.cancel()
            windowToken?.let { inputManager().hideSoftInputFromWindow(it, 0) }
            return true
        }
        return systemBack.commit()
    }

    @Suppress("unused") // Called from Rust.
    fun setBackEnabled(enabled: Boolean) {
        backEnabled = enabled
        syncBackIntercept()
    }

    internal fun syncBackIntercept() {
        val active = resumed && attached && hasWindowFocus() && !disposed
        systemBack.update(active && (backEnabled || textEditMenu.isShowing()))
    }

    fun hostActivity(): SolorActivity = activity

    @Suppress("unused") // Called from Rust.
    fun availableAppIcons(): Array<String> = activity.appIconHost.availableIcons()

    @Suppress("unused") // Called from Rust.
    fun currentAppIcon(): String? = activity.appIconHost.currentIcon()

    @Suppress("unused") // Called from Rust.
    fun setAppIcon(name: String?, immediate: Boolean): Int =
        activity.appIconHost.setIcon(name, immediate)

    @Suppress("unused") // Called from Rust.
    fun placeNativeView(child: View, bounds: IntArray?) {
        if (disposed) return
        val layers = nativeViews ?: NativeViews(this).also { nativeViews = it }
        layers.place(child, bounds)
    }

    fun systemNotifications(): SystemNotifications = activity.systemNotifications

    fun permissionStatus(name: String): Int = activity.runtimePermissions.status(name)

    fun requestPermissions(code: Int, names: Array<String>) {
        if (!resumed || disposed || activity.isFinishing) {
            Bridge.permissionResult(code, null, "Permission requests require a foreground Android Activity")
            return
        }
        activity.runtimePermissions.request(code, names)
    }

    fun requestFiles(token: Long, multiple: Boolean, writable: Boolean, extensions: Array<String>) {
        activity.filePicker.request(token, multiple, writable, extensions)
    }

    fun requestSaveFile(token: Long, name: String) {
        activity.filePicker.save(token, name)
    }

    fun requestDirectory(token: Long, writable: Boolean) {
        activity.filePicker.directory(token, writable)
    }

    fun documentStore(): AndroidDocumentStore = AndroidDocumentStore(activity.applicationContext)

    internal val clipboard: ClipboardManager
        get() = checkNotNull(activity.getSystemService(ClipboardManager::class.java))

    fun readClipboard(): String? {
        val clip = clipboard.primaryClip ?: return null
        for (index in 0 until clip.itemCount) {
            val text = clip.getItemAt(index).text
            if (!text.isNullOrEmpty()) return text.toString()
        }
        return null
    }

    fun writeClipboard(text: String) {
        clipboard.setPrimaryClip(ClipData.newPlainText(null, text))
    }

    fun openUrl(url: String): Boolean {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE)
        return try {
            activity.startActivity(intent)
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }

    @Suppress("unused") // Called from Rust.
    fun prepareOutgoingFiles(sources: Array<String>): Array<OutgoingFile> =
        Array(sources.size) { OutgoingFile.prepare(activity.applicationContext, sources[it]) }

    @Suppress("unused") // Called from Rust.
    fun openSharedFile(files: Array<OutgoingFile>): Boolean = activity.openSharedFile(files.single())

    @Suppress("unused") // Called from Rust.
    fun shareFiles(title: String?, text: String?, files: Array<OutgoingFile>): Boolean =
        activity.shareFiles(title, text, files)

    fun systemFontFiles(): Array<String> {
        if (Build.VERSION.SDK_INT < 29) return emptyArray()
        return SystemFonts.getAvailableFonts()
            .mapNotNull { it.file?.absolutePath }.distinct().sorted().toTypedArray()
    }

    fun systemDefaultFont(): Pair<String, Int>? =
        if (Build.VERSION.SDK_INT >= 31) matchFont(UScript.LATIN, null) else legacyDefaultFont()

    fun systemScriptFont(script: String, locale: String): Pair<String, Int>? {
        if (Build.VERSION.SDK_INT < 31) return null
        val code = UScript.getCodeFromName(script)
        if (code < 0) return null
        return matchFont(code, Locale.forLanguageTag(locale.replace('_', '-')))
    }

    @android.annotation.TargetApi(31)
    private fun matchFont(script: Int, locale: Locale?): Pair<String, Int>? {
        val sample = UScript.getSampleString(script)
        if (sample.isEmpty()) return null
        val paint = Paint().apply {
            typeface = Typeface.DEFAULT
            if (locale != null) textLocale = locale
        }
        val glyphs = TextRunShaper.shapeTextRun(
            sample, 0, sample.length, 0, sample.length, 0f, 0f, false, paint,
        )
        if (glyphs.glyphCount() == 0 || glyphs.getGlyphId(0) == 0) return null
        val face = glyphs.getFont(0)
        return face.file?.absolutePath?.let { it to face.ttcIndex }
    }

    private fun legacyDefaultFont(): Pair<String, Int>? = runCatching {
        val root = Environment.getRootDirectory()
        File(root, "etc/fonts.xml").inputStream().use { stream ->
            val parser = Xml.newPullParser()
            parser.setInput(stream, null)
            var sansSerif = false
            while (parser.next() != XmlPullParser.END_DOCUMENT) {
                if (parser.eventType == XmlPullParser.END_TAG && parser.name == "family") {
                    sansSerif = false
                }
                if (parser.eventType != XmlPullParser.START_TAG) continue
                if (parser.name == "family") {
                    sansSerif = parser.getAttributeValue(null, "name") == "sans-serif"
                }
                if (sansSerif && parser.name == "font" &&
                    parser.getAttributeValue(null, "weight") == "400" &&
                    parser.getAttributeValue(null, "style") == "normal") {
                    val index = parser.getAttributeValue(null, "index")?.toIntOrNull() ?: 0
                    if (parser.next() == XmlPullParser.TEXT) {
                        val name = parser.text.trim()
                        if (name.isNotEmpty()) return@use File(root, "fonts/" + name).absolutePath to index
                    }
                }
            }
            null
        }
    }.getOrNull()

    internal fun requestFrame() = queueFrame(FrameRequest.ONCE)

    private fun queueFrame(request: FrameRequest) {
        if (!resumed || !attached || disposed) return
        handler.removeCallbacks(delayedFrame)
        if (queued == FrameRequest.IDLE) {
            handler.removeCallbacks(idleTrim)
            choreographer.postFrameCallback(frame)
        }
        if (queued != FrameRequest.CONTINUOUS) queued = request
    }

    private fun stopFrames() {
        handler.removeCallbacks(delayedFrame)
        handler.removeCallbacks(idleTrim)
        choreographer.removeFrameCallback(frame)
        queued = FrameRequest.IDLE
    }

    private fun focusChanged() {
        val active = resumed && attached && hasWindowFocus()
        if (!active) {
            systemBack.cancel()
            mouse.reset()
        }
        syncBackIntercept()
        if (hasSession) Bridge.active(active)
        syncIme()
    }

    override fun onWindowFocusChanged(focused: Boolean) {
        super.onWindowFocusChanged(focused)
        if (!focused) cancelTouches()
        focusChanged()
        requestFrame()
    }

    override fun onFocusChanged(focused: Boolean, direction: Int, previous: Rect?) {
        super.onFocusChanged(focused, direction, previous)
        if (!hasSession) return
        if (nativeViews == null) {
            syncIme()
        } else {
            // A native child can request focus from inside a Rust callback.
            post {
                if (!hasSession || disposed || focused != isFocused) return@post
                syncIme()
                if (canAcceptIme() && imeSession == 0L) {
                    windowToken?.let { inputManager().hideSoftInputFromWindow(it, 0) }
                }
            }
        }
        requestFrame()
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        if (changed && (inputConnection != null || selectionHandles.isOpen())) {
            selectionHandles.dismissMagnifier()
            requestFrame()
        }
    }

    fun resume() {
        resumed = true
        motionPreferences.resume()
        accessibility.resume()
        focusChanged()
        wake()
    }

    fun pause() {
        pendingKeyboard = null
        clearFileDrag()
        resumed = false
        motionPreferences.pause()
        accessibility.pause()
        cancelTouches()
        focusChanged()
        stopFrames()
    }

    fun dispose() {
        disposed = true
        edgeArbiter.cancel()
        nativeViews = null
        accessibility.dispose()
        resourceMonitor.close()
        audioRoutes?.close()
        audioRoutes = null
        if (bluetoothLe.isInitialized()) bluetoothLe.value.close()
        if (usb.isInitialized()) usb.value.close()
        motionPreferences.pause()
        if (pointerIcon != null) pointerIcon = null
        systemBack.cancel()
        systemBack.update(false)
        syncIme()
        stopFrames()
        if (hasSession) Bridge.destroy()
        hasSession = false
    }

    override fun surfaceCreated(holder: SurfaceHolder) {}

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (disposed || width <= 0 || height <= 0) return
        selectionHandles.dismissMagnifier()
        insetsDirty = false
        resourceMonitor.start()
        Bridge.attach(
            this, holder.surface, width, height, resources.displayMetrics.density,
            latestInsets, activity.inForeground,
        )
        hasSession = true
        activity.deliverPendingOpenRequests()
        attached = true
        focusChanged()
        wake()
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        if (!attached || disposed) return
        clearFileDrag()
        cancelTouches()
        attached = false
        stopFrames()
        focusChanged()
        Bridge.detachSurface()
    }

    private fun cancelTouches() {
        edgeArbiter.cancel()
        tap = false
        handler.removeCallbacks(longPress)
        for (id in contacts) Bridge.touch(3, id, 0f, 0f, System.nanoTime())
        contacts.clear()
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean =
        forwardKey(event) || super.onKeyDown(code, event)

    override fun onKeyUp(code: Int, event: KeyEvent): Boolean =
        forwardKey(event) || super.onKeyUp(code, event)

    private fun forwardKey(event: KeyEvent): Boolean {
        if (!resumed || !attached || !hasWindowFocus() || !dispatchHardwareKey(event)) return false
        closeTextEditing()
        syncIme(updateSelection = true)
        requestFrame()
        return true
    }

    internal fun inputManager(): InputMethodManager = checkNotNull(activity.getSystemService(InputMethodManager::class.java))

    private fun canAcceptIme() = resumed && attached && !disposed && hasWindowFocus() && isFocused

    internal fun acceptsInput(session: EditorSession): Boolean =
        canAcceptIme() && editorSession === session

    internal fun imeChanged() {
        closeTextEditing()
        selectionChanged()
    }

    private fun activeSelectionSession(): Long =
        if (imeSession != 0L) imeSession else readonlySelectionSession

    internal fun closeTextEditing() {
        val clearReadonly = readonlySelectionSession != 0L &&
            (selectionHandles.isOpen() || textEditMenu.isShowing())
        textEditMenu.close()
        selectionHandles.close()
        if (clearReadonly) {
            Bridge.imeTextAction(readonlySelectionSession, 4)
            requestFrame()
        }
    }

    private fun dismissTextEditMenu(): Boolean {
        if (!textEditMenu.isShowing()) return false
        closeTextEditing()
        return true
    }

    internal fun openTextEditMenu(session: Long) {
        if (session != 0L && session == activeSelectionSession() && canAcceptIme()) {
            textEditMenu.open(session)
            requestFrame()
        }
    }

    internal fun textHandleDragging(dragging: Boolean) = textEditMenu.setDragging(dragging)

    internal fun performTextAction(session: Long, item: Int): Boolean {
        if (session == 0L || session != activeSelectionSession() || !canAcceptIme()) return false
        val operation = when (item) {
            android.R.id.selectAll -> 0
            android.R.id.copy -> 1
            android.R.id.cut -> 2
            android.R.id.paste, android.R.id.pasteAsPlainText -> 3
            else -> return false
        }
        if (!Bridge.imeTextAction(session, operation)) return false
        if (item != android.R.id.selectAll) closeTextEditing()
        if (item != android.R.id.copy) selectionChanged()
        return true
    }

    internal fun selectionChanged() {
        syncIme(updateSelection = true)
        requestFrame()
    }

    @Suppress("unused") // Called from Rust.
    fun setSoftKeyboardVisible(visible: Boolean) {
        // A request can originate inside a Rust focus callback. Sync after dispatch returns.
        pendingKeyboard = visible
        wake()
    }

    private fun syncIme(show: Boolean = false, updateSelection: Boolean = false) {
        val active = canAcceptIme()
        val requested = if (active) pendingKeyboard else null
        if (active) pendingKeyboard = null
        val next = if (active) Bridge.imeSession() else 0L
        if (imeSession != next) {
            handler.removeCallbacks(longPress)
            closeTextEditing()
            editorSession = if (next == 0L) null else EditorSession(next)
            inputManager().restartInput(this)
            if (next == 0L && (isFocused || nativeViews == null)) {
                windowToken?.let { inputManager().hideSoftInputFromWindow(it, 0) }
            }
        }
        val nextReadonly = if (active && next == 0L) Bridge.textSelectionSession() else 0L
        if (readonlySelectionSession != nextReadonly) {
            handler.removeCallbacks(longPress)
            closeTextEditing()
            readonlySelectionSession = nextReadonly
        }
        if (next != 0L) {
            inputConnection?.let { connection ->
                connection.refreshTextContext()
                if (updateSelection) connection.updateSelection()
            }
            if (requested == false) {
                windowToken?.let { inputManager().hideSoftInputFromWindow(it, 0) }
            } else if (requested == true || show) {
                inputManager().showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }

    override fun onCheckIsTextEditor(): Boolean = imeSession != 0L && canAcceptIme()

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        if (!onCheckIsTextEditor()) return null
        val session = editorSession ?: return null
        val editor = Bridge.imeEditor(session.token, Build.VERSION.SDK_INT >= 30) ?: return null
        info.inputType = editor.inputType
        info.imeOptions = editor.imeOptions
        info.initialSelStart = editor.anchor
        info.initialSelEnd = editor.head
        if (Build.VERSION.SDK_INT >= 30) {
            editor.surroundingText?.let { info.setInitialSurroundingSubText(it, editor.surroundingOffset) }
        }
        return SolorInputConnection(this, session, editor)
    }

    override fun onHoverEvent(event: MotionEvent): Boolean =
        forwardMouse(event) || super.onHoverEvent(event)

    override fun onDragEvent(event: DragEvent): Boolean {
        if (!hasSession || !resumed || !attached || disposed) return false
        return when (event.action) {
            DragEvent.ACTION_DRAG_STARTED -> event.clipDescription != null
            DragEvent.ACTION_DRAG_ENTERED -> true
            DragEvent.ACTION_DRAG_LOCATION -> {
                Bridge.fileDrag(true, event.x, event.y)
                requestFrame()
                true
            }
            DragEvent.ACTION_DRAG_EXITED, DragEvent.ACTION_DRAG_ENDED -> {
                clearFileDrag()
                requestFrame()
                true
            }
            DragEvent.ACTION_DROP -> try {
                Bridge.fileDrag(true, event.x, event.y) && receiveFileDrop(activity, event)
            } finally {
                clearFileDrag()
                requestFrame()
            }
            else -> super.onDragEvent(event)
        }
    }

    private fun clearFileDrag() {
        if (hasSession) Bridge.fileDrag(false, 0f, 0f)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean =
        forwardMouse(event) || super.onGenericMotionEvent(event)

    private fun forwardMouse(event: MotionEvent): Boolean {
        if (!resumed || !attached || disposed || !hasWindowFocus() ||
            !event.isFromSource(InputDevice.SOURCE_MOUSE)) return false
        if (event.actionMasked == MotionEvent.ACTION_DOWN && event.buttonState != 0) requestFocus()
        if (!mouse.dispatch(event)) return false
        requestFrame()
        return true
    }

    private fun deliverPrimaryDown(id: Int, x: Float, y: Float, timestamp: Long) {
        tap = true
        longPressed = false
        closeTextEditing()
        requestFocus()
        tapX = x
        tapY = y
        contacts.add(id)
        Bridge.touch(0, id, x, y, timestamp)
    }

    private fun finishPrimaryDown() {
        syncIme(show = false, updateSelection = true)
        val active = activeSelectionSession()
        val hit = (imeSession != 0L && Bridge.imeHit(tapX, tapY)) ||
            (readonlySelectionSession != 0L && Bridge.textSelectionHit(tapX, tapY))
        if (active != 0L && hit) {
            handler.postDelayed(longPress, ViewConfiguration.getLongPressTimeout().toLong())
        }
    }

    private fun flushPendingEdgeDown(down: EdgeGestureArbiter.PendingDown, replayMove: Boolean) {
        if (!resumed || !attached || disposed) return
        deliverPrimaryDown(down.id, down.x, down.y, down.timestamp)
        if (replayMove && (abs(down.lastX - down.x) > touchSlop || abs(down.lastY - down.y) > touchSlop)) {
            tap = false
            handler.removeCallbacks(longPress)
            Bridge.touch(2, down.id, down.lastX, down.lastY, down.lastTimestamp)
            imeSelectionDirty = true
        } else {
            finishPrimaryDown()
        }
        requestFrame()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!resumed || !attached) return false
        if (event.isFromSource(InputDevice.SOURCE_MOUSE)) return forwardMouse(event)
        if (longPressed && event.actionMasked != MotionEvent.ACTION_DOWN) {
            if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
                longPressed = false
            }
            return true
        }
        val timestamp = if (Build.VERSION.SDK_INT >= 34) event.eventTimeNanos else event.eventTime * 1_000_000L
        if (edgeArbiter.handle(event, width, timestamp) == EdgeGestureArbiter.Decision.CONSUME) {
            return true
        }
        val index = event.actionIndex
        val releasedDrag = event.actionMasked == MotionEvent.ACTION_UP && !tap
        var showIme = false
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                deliverPrimaryDown(
                    event.getPointerId(index),
                    event.getX(index),
                    event.getY(index),
                    timestamp,
                )
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                tap = false
                handler.removeCallbacks(longPress)
                val id = event.getPointerId(index)
                contacts.add(id)
                Bridge.touch(0, id, event.getX(index), event.getY(index), timestamp)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val id = event.getPointerId(index)
                handler.removeCallbacks(longPress)
                if (contacts.remove(id)) Bridge.touch(1, id, event.getX(index), event.getY(index), timestamp)
                showIme = tap && event.actionMasked == MotionEvent.ACTION_UP &&
                    abs(event.getX(index) - tapX) <= touchSlop && abs(event.getY(index) - tapY) <= touchSlop &&
                    Bridge.imeHit(event.getX(index), event.getY(index))
                tap = false
            }
            MotionEvent.ACTION_MOVE -> {
                if (tap && (abs(event.x - tapX) > touchSlop || abs(event.y - tapY) > touchSlop)) {
                    tap = false
                    handler.removeCallbacks(longPress)
                }
                for (i in 0 until event.pointerCount) {
                    val id = event.getPointerId(i)
                    if (id in contacts) Bridge.touch(2, id, event.getX(i), event.getY(i), timestamp)
                }
            }
            MotionEvent.ACTION_CANCEL -> cancelTouches()
        }
        if (event.actionMasked == MotionEvent.ACTION_MOVE) {
            imeSelectionDirty = true
        } else if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            finishPrimaryDown()
        } else {
            syncIme(show = showIme, updateSelection = true)
            if (showIme && imeSession != 0L) selectionHandles.open(imeSession)
        }
        if (releasedDrag) queueFrame(FrameRequest.CONTINUOUS) else requestFrame()
        return true
    }
}
