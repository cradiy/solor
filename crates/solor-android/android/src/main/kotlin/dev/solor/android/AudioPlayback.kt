package dev.solor.android

import android.content.Context
import android.content.res.AssetFileDescriptor
import android.graphics.Bitmap
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import java.io.FileNotFoundException
import java.io.IOException
import java.util.concurrent.CancellationException
import java.util.concurrent.ExecutionException
import java.util.concurrent.FutureTask
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

internal class AudioPlaybackHost(private val context: Context) {
    enum class Background { INACTIVE, STARTING, READY }

    private val sessions = mutableSetOf<AudioPlayback>()
    @Volatile var foreground = false
        private set
    @Volatile private var background = Background.INACTIVE
    val canPlay get() = foreground || background == Background.READY
    private var closed = false
    private var metadataThread: HandlerThread? = null
    private var metadataHandler: Handler? = null

    @Synchronized
    @Suppress("unused") // Called from Rust.
    fun open(id: Long, location: String, document: Boolean, video: Boolean): AudioPlayback? {
        if (closed) return null
        check(Build.VERSION.SDK_INT >= 26) { "Android media playback requires API level 26" }
        return AudioPlayback(this, context, id, location, document, video).also(sessions::add)
    }

    @Synchronized
    @Suppress("unused") // Called from Rust.
    fun openFrameExtractor(location: String, document: Boolean): VideoFrameExtractor? {
        if (closed) return null
        check(Build.VERSION.SDK_INT >= 26) { "Android media playback requires API level 26" }
        return VideoFrameExtractor(context.applicationContext, location, document)
    }

    @Synchronized
    fun start() {
        foreground = !closed
        sessions.forEach { it.startPendingPlayback() }
    }

    @Synchronized
    fun stop() {
        foreground = false
        if (background == Background.INACTIVE) pauseAll()
    }

    @Synchronized
    fun setBackground(state: Background) {
        if (background == state) return
        background = state
        when (state) {
            Background.INACTIVE -> if (!foreground) pauseAll()
            Background.STARTING -> Unit
            Background.READY -> sessions.forEach { it.startPendingPlayback() }
        }
    }

    @Synchronized
    fun pauseAll() {
        sessions.forEach { it.pauseInBackground() }
    }

    @Synchronized
    fun close() {
        closed = true
        foreground = false
        background = Background.INACTIVE
        sessions.toList().forEach { it.close() }
        metadataThread?.quitSafely()
        metadataThread = null
        metadataHandler = null
    }

    @Synchronized
    fun remove(session: AudioPlayback) {
        sessions.remove(session)
        metadataHandler?.removeCallbacksAndMessages(session)
        metadataHandler?.removeCallbacksAndMessages(session.previewRequest)
    }

    @Synchronized
    fun readMedia(session: AudioPlayback, token: Any, read: Runnable) {
        if (closed || session !in sessions) return
        val handler = metadataHandler ?: Handler(
            HandlerThread("Solor audio metadata").apply { start() }.also { metadataThread = it }.looper,
        ).also { metadataHandler = it }
        handler.removeCallbacksAndMessages(token)
        handler.postAtTime(read, token, SystemClock.uptimeMillis())
    }

    @Synchronized
    fun videoSession(id: Long): AudioPlayback? = sessions.firstOrNull { it.id == id }
}

internal class AudioPlayback(
    private val host: AudioPlaybackHost,
    private val context: Context,
    val id: Long,
    private val location: String,
    private val document: Boolean,
    private val video: Boolean,
) {
    // These values are shared with the Rust session's JNI bridge.
    private enum class State(val code: Int) {
        LOADING(0), PAUSED(1), PLAYING(2), STOPPED(3), ENDED(4), FAILED(5),
    }
    private data class Seek(val position: Long, val preview: Boolean)

    private val thread = HandlerThread("Solor audio").apply { start() }
    private val handler = Handler(thread.looper)
    private val closed = AtomicBoolean()
    private val pendingRate = AtomicReference<FutureTask<Unit>?>(null)

    // Player state and all native media operations belong to the playback Looper.
    private var player: PlaybackEngine? = null
    private var state = State.LOADING
    private var prepared = false
    private var preparing = false
    private var playRequested = false
    private var pendingSeek: Seek? = null
    private var activeSeek: Seek? = null
    private var videoOutput: VideoOutput? = null
    private var nativeVideoSurface: Surface? = null
    private var videoWidth = 0
    private var videoHeight = 0
    internal val previewRequest = Any()
    private var previewRevision = 0L
    private var duration = -1L
    private var unseekable = false
    private val seekable get() = duration > 0 && !unseekable
    private var gain = 1f
    private var requestedRate = 1f
    private var focus: AudioFocusRequest? = null
    private var focusGeneration = 0L
    private val audioManager = context.getSystemService(AudioManager::class.java)
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
        .build()
    private val tick = Runnable { operate { samplePlayback() } }

    init {
        post {
            val events = PlaybackEvents(
                prepared = { operate { player?.let(::onPrepared) } },
                seekCompleted = { operate { player?.let(::onSeekComplete) } },
                completed = { operate { complete() } },
                unseekable = {
                    operate {
                        unseekable = true
                        if (prepared) report()
                    }
                },
                videoSizeChanged = { width, height -> operate { updateVideoSize(width, height) } },
                failed = { message -> operate { fail(message) } },
            )
            val media = if (video) {
                createVideoEngine(context, thread.looper, events)
            } else {
                AudioEngine(attributes, events, ::openDocument)
            }
            player = media
            media.open(location, document)
            prepare(media)
        }
    }

    private fun updateVideoSize(width: Int, height: Int) {
        if (width <= 0 || height <= 0 || (width == videoWidth && height == videoHeight)) return
        val firstSize = videoWidth <= 0 || videoHeight <= 0
        videoWidth = width
        videoHeight = height
        if (firstSize || state == State.PLAYING) announceVideo()
    }

    fun setVideoOutput(surface: Surface?, readPixels: Boolean) {
        if (!video) return
        post {
            val media = player ?: return@post
            if (readPixels) {
                if (videoOutput != null) return@post
                val output = VideoOutput()
                videoOutput = output
                output.open(handler) {
                    operate {
                        val playing = state == State.PLAYING && activeSeek == null
                        output.readFrame(videoWidth, videoHeight, playing)?.let { frame ->
                            Bridge.videoFrame(id, videoWidth, videoHeight, media.position, true, frame)
                        }
                    }
                }
                media.setSurface(checkNotNull(output.surface))
                nativeVideoSurface = null
                Log.d("Solor", "Android video $id uses pixel readback")
                if (prepared && state != State.PLAYING && activeSeek == null) {
                    readPreview(media.position, keyframe = false)
                }
            } else {
                val target = surface?.takeIf { it.isValid }
                if (nativeVideoSurface === target && videoOutput == null) return@post
                media.setSurface(target)
                nativeVideoSurface = target
                videoOutput?.close()
                videoOutput = null
                if (target != null) {
                    Log.d("Solor", "Android video $id uses a compositor surface")
                } else if (prepared && state != State.PLAYING && activeSeek == null) {
                    readPreview(media.position, keyframe = false)
                }
            }
        }
    }

    private fun announceVideo() {
        if (!video || videoWidth <= 0 || videoHeight <= 0 || closed.get()) return
        val position = if (prepared) player?.position ?: -1L else -1L
        Bridge.videoFrame(id, videoWidth, videoHeight, position, state == State.PLAYING, null)
    }

    @Suppress("unused") // Called from Rust.
    fun readMetadata() {
        host.readMedia(this, this) read@{
            if (closed.get()) return@read
            val tags = try {
                loadMetadata()
            } catch (_: IOException) {
                Log.d("Solor", "Could not read Android media metadata")
                return@read
            } catch (_: RuntimeException) {
                Log.d("Solor", "Android could not extract metadata from this media source")
                return@read
            }
            if (!closed.get() && tags != null) {
                Bridge.audioMetadata(id, tags.title, tags.artist, tags.album, tags.cover)
            }
        }
    }

    private fun openDocument(): AssetFileDescriptor =
        context.contentResolver.openAssetFileDescriptor(Uri.parse(location), "r")
            ?: throw FileNotFoundException("Media document is unavailable")

    private fun loadMetadata(): AudioTrackMetadata? {
        val retriever = MediaMetadataRetriever()
        try {
            configureRetriever(retriever)
            val title = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE)
            val artist = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST)
            val album = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM)
            val cover = retriever.embeddedPicture
            if (title == null && artist == null && album == null && cover == null) return null
            return AudioTrackMetadata(title, artist, album, cover)
        } finally {
            retriever.release()
        }
    }

    private fun configureRetriever(retriever: MediaMetadataRetriever) {
        if (document) {
            openDocument().use { asset ->
                val length = asset.declaredLength
                if (length < 0) {
                    retriever.setDataSource(asset.fileDescriptor)
                } else {
                    retriever.setDataSource(asset.fileDescriptor, asset.startOffset, length)
                }
            }
        } else {
            retriever.setDataSource(location)
        }
    }

    private fun readPreview(position: Long, keyframe: Boolean) {
        val revision = ++previewRevision
        val knownWidth = videoWidth
        val knownHeight = videoHeight
        host.readMedia(this, previewRequest) read@{
            if (closed.get()) return@read
            val retriever = MediaMetadataRetriever()
            try {
                configureRetriever(retriever)
                val mode = if (keyframe) MediaMetadataRetriever.OPTION_CLOSEST_SYNC else MediaMetadataRetriever.OPTION_CLOSEST
                val micros = position.coerceIn(0, Long.MAX_VALUE / 1000) * 1000
                var width = knownWidth
                var height = knownHeight
                if (width <= 0 || height <= 0) {
                    width = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
                    height = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
                    val rotation = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toIntOrNull()
                    if (rotation == 90 || rotation == 270) {
                        val unrotatedWidth = width
                        width = height
                        height = unrotatedWidth
                    }
                }
                if (width > 0 && height > 0 && (knownWidth <= 0 || knownHeight <= 0)) {
                    val discoveredWidth = width
                    val discoveredHeight = height
                    post {
                        if (videoWidth <= 0 || videoHeight <= 0) {
                            videoWidth = discoveredWidth
                            videoHeight = discoveredHeight
                            announceVideo()
                        }
                    }
                }
                val bitmap = if (Build.VERSION.SDK_INT >= 27 && width > 0 && height > 0) {
                    val display = context.resources.displayMetrics
                    val scale = minOf(1.0, display.widthPixels.toDouble() / width, display.heightPixels.toDouble() / height)
                    retriever.getScaledFrameAtTime(micros, mode,
                        (width * scale).toInt().coerceAtLeast(1), (height * scale).toInt().coerceAtLeast(1))
                } else {
                    retriever.getFrameAtTime(micros, mode)
                } ?: return@read
                val previewWidth = bitmap.width
                val previewHeight = bitmap.height
                val frame = try {
                    previewPixels(bitmap)
                } finally {
                    bitmap.recycle()
                }
                post {
                    if (revision == previewRevision && activeSeek == null && state != State.PLAYING) {
                        Bridge.videoFrame(id, previewWidth, previewHeight, position, false, frame)
                    }
                }
            } catch (_: IOException) {
                Log.d("Solor", "Could not read the Android video preview")
            } catch (_: RuntimeException) {
                Log.d("Solor", "Android could not extract a video preview")
            } finally {
                try {
                    retriever.release()
                } catch (_: IOException) {
                    Log.d("Solor", "Could not release the Android video preview extractor")
                }
            }
        }
    }

    private fun previewPixels(bitmap: Bitmap): ByteArray {
        val row = IntArray(bitmap.width)
        val pixels = ByteArray(Math.multiplyExact(Math.multiplyExact(bitmap.width, bitmap.height), 4))
        var index = 0
        for (y in 0 until bitmap.height) {
            bitmap.getPixels(row, 0, bitmap.width, 0, y, bitmap.width, 1)
            for (argb in row) {
                pixels[index++] = (argb shr 16).toByte()
                pixels[index++] = (argb shr 8).toByte()
                pixels[index++] = argb.toByte()
                pixels[index++] = (argb ushr 24).toByte()
            }
        }
        return pixels
    }

    private class AudioTrackMetadata(
        val title: String?,
        val artist: String?,
        val album: String?,
        val cover: ByteArray?,
    )

    @Suppress("unused") // Called from Rust.
    fun command(command: Int, position: Long, volume: Float): Boolean = post {
        when (command) {
            0 -> play()
            1 -> pause()
            2 -> stop()
            3 -> seek(position)
            4 -> {
                gain = volume
                if (prepared) player?.setVolume(gain)
            }
            5 -> if (playRequested) pause() else play()
            6 -> seek(position, preview = true)
            else -> error("Unknown Android audio command")
        }
    }

    @Suppress("unused") // Called from the Rust audio worker.
    fun setPlaybackRate(rate: Float) {
        if (Looper.myLooper() == handler.looper) {
            changePlaybackRate(rate)
            return
        }
        val task = FutureTask { changePlaybackRate(rate) }
        check(pendingRate.compareAndSet(null, task)) { "Android audio already has a pending rate change" }
        try {
            check(!closed.get() && handler.post(task)) { "Android audio session is closed" }
            task.get()
        } catch (_: CancellationException) {
            error("Android audio session is closed")
        } catch (error: ExecutionException) {
            throw error.cause ?: error
        } finally {
            pendingRate.compareAndSet(task, null)
        }
    }

    private fun changePlaybackRate(rate: Float) {
        check(!closed.get()) { "Android audio session is closed" }
        if (requestedRate == rate) return
        if (state == State.PLAYING) {
            checkNotNull(player).setRate(rate)
            operate { report() }
        }
        requestedRate = rate
    }

    fun pauseInBackground() {
        post { pause(suspended = true) }
    }

    fun startPendingPlayback() {
        post { if (playRequested) play() }
    }

    fun close() {
        if (!closed.compareAndSet(false, true)) return
        pendingRate.getAndSet(null)?.cancel(false)
        host.remove(this)
        handler.post { release() }
    }

    private fun post(action: () -> Unit): Boolean =
        !closed.get() && handler.post { operate(action) }

    private fun operate(action: () -> Unit) {
        if (closed.get() || state == State.FAILED) return
        try {
            action()
        } catch (_: FileNotFoundException) {
            fail("Android media file is unavailable")
        } catch (_: SecurityException) {
            fail("Android denied access to the media file")
        } catch (_: IOException) {
            fail("Android could not read the media file")
        } catch (_: IllegalArgumentException) {
            fail("Android could not open this media source")
        } catch (_: IllegalStateException) {
            fail("Android rejected the media operation")
        }
    }

    private fun prepare(media: PlaybackEngine) {
        if (preparing) return
        preparing = true
        media.prepare()
    }

    private fun onPrepared(media: PlaybackEngine) {
        preparing = false
        prepared = true
        duration = media.duration
        media.setVolume(gain)
        val pending = pendingSeek
        pendingSeek = null
        if (pending != null) seek(pending.position, pending.preview)
        if (video && activeSeek == null && (!playRequested || videoWidth <= 0 || videoHeight <= 0)) {
            readPreview(0, keyframe = false)
        }
        if (playRequested) {
            play()
        } else {
            if (state == State.LOADING) state = State.PAUSED
            report()
            announceVideo()
        }
    }

    private fun play() {
        val media = player ?: return
        playRequested = true
        if (!host.canPlay) {
            if (prepared && state == State.LOADING) {
                state = State.PAUSED
                report()
            }
            return
        }
        if (!prepared) {
            prepare(media)
            return
        }
        if (state == State.PLAYING) return
        if (!acquireFocus()) {
            fail("Android audio focus is unavailable")
            return
        }
        try {
            media.play(requestedRate)
        } catch (_: IllegalArgumentException) {
            fail("Android could not play this source at ${requestedRate}×")
            return
        }
        state = State.PLAYING
        ++previewRevision
        announceVideo()
        samplePlayback()
    }

    private fun pause(suspended: Boolean = false) {
        val requested = playRequested
        playRequested = false
        if (state != State.PLAYING) {
            if (video && suspended && requested) report(suspended = true)
            return
        }
        player?.pause()
        state = State.PAUSED
        endPlayback(suspended)
        if (video && activeSeek == null && videoOutput == null && nativeVideoSurface?.isValid != true) {
            readPreview(player?.position ?: 0L, keyframe = false)
        }
    }

    private fun stop() {
        playRequested = false
        pendingSeek = null
        activeSeek = null
        if (prepared) {
            player?.stop()
            prepared = false
        }
        state = State.STOPPED
        endPlayback()
        if (video) readPreview(0, keyframe = false)
    }

    private fun seek(position: Long, preview: Boolean = false) {
        val media = player ?: return
        if (unseekable || duration == 0L) return
        val request = Seek(position, preview)
        if (!prepared) {
            pendingSeek = request
            prepare(media)
            return
        }
        if (!seekable) return
        ++previewRevision
        if (activeSeek != null) {
            pendingSeek = request
            return
        }
        activeSeek = request
        if (state == State.ENDED || state == State.STOPPED) state = State.PAUSED
        media.seek(position.coerceIn(0L, duration), preview)
        report()
    }

    private fun onSeekComplete(media: PlaybackEngine) {
        val finished = activeSeek ?: return
        activeSeek = null
        val pending = pendingSeek
        pendingSeek = null
        if (pending != null) {
            seek(pending.position, pending.preview)
            return
        }
        report(seekCompleted = true)
        if (video && state != State.PLAYING) {
            readPreview(media.position, finished.preview)
        }
    }

    private fun complete() {
        if (state != State.PLAYING) return
        playRequested = false
        state = State.ENDED
        endPlayback()
    }

    private fun endPlayback(suspended: Boolean = false) {
        handler.removeCallbacks(tick)
        abandonFocus()
        report(suspended = suspended)
    }

    private fun acquireFocus(): Boolean {
        if (focus != null) return true
        val manager = audioManager ?: return false
        val generation = ++focusGeneration
        val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attributes)
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener({ change ->
                if (change < 0 && focus != null && focusGeneration == generation) {
                    operate { pause(suspended = true) }
                }
            }, handler)
            .build()
        if (manager.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            return false
        }
        focus = request
        return true
    }

    private fun abandonFocus() {
        focus?.let { audioManager?.abandonAudioFocusRequest(it) }
        focus = null
    }

    private fun samplePlayback() {
        if (state != State.PLAYING) return
        report()
        handler.postDelayed(tick, 200L)
    }

    private fun report(seekCompleted: Boolean = false, suspended: Boolean = false) {
        if (closed.get()) return
        val position = when {
            state == State.STOPPED -> 0L
            state == State.ENDED && duration >= 0 -> duration
            prepared -> player?.position?.coerceAtLeast(0) ?: -1L
            else -> -1L
        }
        Bridge.audioState(id, state.code, position, duration, seekable, seekCompleted, suspended, null)
    }

    private fun fail(error: String) {
        if (!closed.compareAndSet(false, true)) return
        state = State.FAILED
        pendingRate.getAndSet(null)?.cancel(false)
        try {
            Bridge.audioState(id, state.code, -1L, -1L, false, false, false, error)
        } finally {
            host.remove(this)
            release()
        }
    }

    private fun release() {
        handler.removeCallbacksAndMessages(null)
        try {
            abandonFocus()
        } finally {
            try {
                player?.release()
                player = null
            } finally {
                try {
                    videoOutput?.close()
                    videoOutput = null
                } finally {
                    thread.quitSafely()
                }
            }
        }
    }
}
