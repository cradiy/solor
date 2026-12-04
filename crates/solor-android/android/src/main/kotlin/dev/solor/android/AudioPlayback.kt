package dev.solor.android

import android.content.Context
import android.content.res.AssetFileDescriptor
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadataRetriever
import android.media.MediaPlayer
import android.media.PlaybackParams
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Log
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
    fun open(id: Long, location: String, document: Boolean): AudioPlayback? {
        if (closed) return null
        check(Build.VERSION.SDK_INT >= 26) { "Android audio requires API level 26" }
        return AudioPlayback(this, context, id, location, document).also(sessions::add)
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
    }

    @Synchronized
    fun readMetadata(session: AudioPlayback, read: Runnable) {
        if (closed || session !in sessions) return
        val handler = metadataHandler ?: Handler(
            HandlerThread("Solor audio metadata").apply { start() }.also { metadataThread = it }.looper,
        ).also { metadataHandler = it }
        handler.removeCallbacksAndMessages(session)
        handler.postAtTime(read, session, SystemClock.uptimeMillis())
    }
}

internal class AudioPlayback(
    private val host: AudioPlaybackHost,
    private val context: Context,
    private val id: Long,
    private val location: String,
    private val document: Boolean,
) {
    // These values are shared with the Rust session's JNI bridge.
    private enum class State(val code: Int) {
        LOADING(0), PAUSED(1), PLAYING(2), STOPPED(3), ENDED(4), FAILED(5),
    }

    private val thread = HandlerThread("Solor audio").apply { start() }
    private val handler = Handler(thread.looper)
    private val closed = AtomicBoolean()
    private val pendingRate = AtomicReference<FutureTask<Unit>?>(null)

    // Player state and all native media operations belong to the playback Looper.
    private var player: MediaPlayer? = null
    private var state = State.LOADING
    private var prepared = false
    private var preparing = false
    private var playRequested = false
    private var pendingSeek: Long? = null
    private var duration = -1L
    private var unseekable = false
    private val seekable get() = duration > 0 && !unseekable
    private var gain = 1f
    private var requestedRate = 1f
    private var appliedRate = 1f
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
            val media = MediaPlayer()
            player = media
            media.setAudioAttributes(attributes)
            media.setOnPreparedListener { operate { onPrepared(it) } }
            media.setOnSeekCompleteListener { operate { report(seekCompleted = true) } }
            media.setOnCompletionListener { operate { complete() } }
            media.setOnErrorListener { _, what, extra ->
                operate { fail("Android audio playback failed ($what, $extra)") }
                true
            }
            media.setOnInfoListener { _, what, _ ->
                if (what != MediaPlayer.MEDIA_INFO_NOT_SEEKABLE) {
                    false
                } else {
                    operate {
                        unseekable = true
                        report()
                    }
                    true
                }
            }
            if (document) {
                openDocument().use { media.setDataSource(it) }
            } else {
                media.setDataSource(location)
            }
            prepare(media)
        }
    }

    @Suppress("unused") // Called from Rust.
    fun readMetadata() {
        host.readMetadata(this) read@{
            if (closed.get()) return@read
            val tags = try {
                loadMetadata()
            } catch (_: IOException) {
                Log.d("Solor", "Could not read Android audio metadata")
                return@read
            } catch (_: RuntimeException) {
                Log.d("Solor", "Android could not extract metadata from this audio source")
                return@read
            }
            if (!closed.get() && tags != null) {
                Bridge.audioMetadata(id, tags.title, tags.artist, tags.album, tags.cover)
            }
        }
    }

    private fun openDocument(): AssetFileDescriptor =
        context.contentResolver.openAssetFileDescriptor(Uri.parse(location), "r")
            ?: throw FileNotFoundException("Audio document is unavailable")

    private fun loadMetadata(): AudioTrackMetadata? {
        val retriever = MediaMetadataRetriever()
        try {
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
                if (prepared) player?.setVolume(gain, gain)
            }
            5 -> if (playRequested) pause() else play()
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
        // Applying nonzero PlaybackParams starts a prepared MediaPlayer.
        if (state == State.PLAYING && appliedRate != rate) {
            applyPlaybackRate(checkNotNull(player), rate)
            operate { report() }
        }
        requestedRate = rate
    }

    private fun applyPlaybackRate(media: MediaPlayer, rate: Float) {
        media.playbackParams = PlaybackParams()
            .setSpeed(rate)
            .setPitch(1f)
            .setAudioFallbackMode(PlaybackParams.AUDIO_FALLBACK_MODE_FAIL)
        appliedRate = rate
    }

    fun pauseInBackground() {
        post { pause() }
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
            fail("Android audio file is unavailable")
        } catch (_: SecurityException) {
            fail("Android denied access to the audio file")
        } catch (_: IOException) {
            fail("Android could not read the audio file")
        } catch (_: IllegalArgumentException) {
            fail("Android could not open this audio source")
        } catch (_: IllegalStateException) {
            fail("Android rejected the audio operation")
        }
    }

    private fun prepare(media: MediaPlayer) {
        if (preparing) return
        preparing = true
        media.prepareAsync()
    }

    private fun onPrepared(media: MediaPlayer) {
        preparing = false
        prepared = true
        duration = media.duration.coerceAtLeast(-1).toLong()
        media.setVolume(gain, gain)
        val position = pendingSeek
        pendingSeek = null
        if (position != null) seek(position)
        if (playRequested) {
            play()
        } else {
            if (state == State.LOADING) state = State.PAUSED
            report()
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
        if (requestedRate == 1f && appliedRate == 1f) {
            media.start()
        } else {
            try {
                applyPlaybackRate(media, requestedRate)
            } catch (_: IllegalArgumentException) {
                fail("Android could not play this source at ${requestedRate}×")
                return
            }
            if (state == State.ENDED) media.start()
        }
        state = State.PLAYING
        samplePlayback()
    }

    private fun pause() {
        playRequested = false
        if (state != State.PLAYING) return
        player?.pause()
        state = State.PAUSED
        endPlayback()
    }

    private fun stop() {
        playRequested = false
        pendingSeek = null
        if (prepared) {
            player?.stop()
            prepared = false
        }
        state = State.STOPPED
        endPlayback()
    }

    private fun seek(position: Long) {
        val media = player ?: return
        if (unseekable || duration == 0L) return
        if (!prepared) {
            pendingSeek = position
            prepare(media)
            return
        }
        if (!seekable) return
        media.seekTo(position.coerceIn(0L, duration), MediaPlayer.SEEK_CLOSEST)
        if (state == State.ENDED || state == State.STOPPED) state = State.PAUSED
        report()
    }

    private fun complete() {
        if (state != State.PLAYING) return
        playRequested = false
        state = State.ENDED
        endPlayback()
    }

    private fun endPlayback() {
        handler.removeCallbacks(tick)
        abandonFocus()
        report()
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
                    operate { pause() }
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

    private fun report(seekCompleted: Boolean = false) {
        if (closed.get()) return
        val position = when {
            state == State.STOPPED -> 0L
            state == State.ENDED && duration >= 0 -> duration
            prepared -> player?.currentPosition?.coerceAtLeast(0)?.toLong() ?: -1L
            else -> -1L
        }
        Bridge.audioState(id, state.code, position, duration, seekable, seekCompleted, null)
    }

    private fun fail(error: String) {
        if (!closed.compareAndSet(false, true)) return
        state = State.FAILED
        pendingRate.getAndSet(null)?.cancel(false)
        try {
            Bridge.audioState(id, state.code, -1L, -1L, false, false, error)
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
                thread.quitSafely()
            }
        }
    }
}
