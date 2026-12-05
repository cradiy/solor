package dev.solor.android

import android.content.res.AssetFileDescriptor
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.media.PlaybackParams
import android.view.Surface

/** Implementations and their callbacks are confined to the playback Looper. */
internal interface PlaybackEngine {
    val position: Long
    val duration: Long

    fun open(location: String, document: Boolean)
    fun prepare()
    fun play(rate: Float)
    fun pause()
    fun stop()
    fun seek(position: Long, preview: Boolean)
    fun setRate(rate: Float)
    fun setVolume(gain: Float)
    fun setSurface(surface: Surface?)
    fun release()
}

internal class PlaybackEvents(
    val prepared: () -> Unit,
    val seekCompleted: () -> Unit,
    val completed: () -> Unit,
    val unseekable: () -> Unit,
    val videoSizeChanged: (Int, Int) -> Unit,
    val failed: (String) -> Unit,
)

internal class AudioEngine(
    attributes: AudioAttributes,
    events: PlaybackEvents,
    private val openDocument: () -> AssetFileDescriptor,
) : PlaybackEngine {
    private val media = MediaPlayer()
    private var appliedRate = 1f

    override val position get() = media.currentPosition.toLong()
    override val duration get() = media.duration.coerceAtLeast(-1).toLong()

    init {
        media.setAudioAttributes(attributes)
        media.setOnPreparedListener { events.prepared() }
        media.setOnSeekCompleteListener { events.seekCompleted() }
        media.setOnCompletionListener { events.completed() }
        media.setOnErrorListener { _, what, extra ->
            events.failed("Android audio playback failed ($what, $extra)")
            true
        }
        media.setOnInfoListener { _, what, _ ->
            if (what != MediaPlayer.MEDIA_INFO_NOT_SEEKABLE) return@setOnInfoListener false
            events.unseekable()
            true
        }
    }

    override fun open(location: String, document: Boolean) {
        if (document) {
            openDocument().use { media.setDataSource(it) }
        } else {
            media.setDataSource(location)
        }
    }

    override fun prepare() = media.prepareAsync()
    override fun play(rate: Float) {
        if (rate == 1f && appliedRate == 1f) {
            media.start()
        } else {
            setRate(rate)
            if (!media.isPlaying) media.start()
        }
    }

    override fun pause() = media.pause()
    override fun stop() = media.stop()
    override fun seek(position: Long, preview: Boolean) {
        val mode = if (preview) MediaPlayer.SEEK_CLOSEST_SYNC else MediaPlayer.SEEK_CLOSEST
        media.seekTo(position, mode)
    }

    override fun setRate(rate: Float) {
        // Nonzero PlaybackParams also resumes a paused MediaPlayer.
        media.playbackParams = PlaybackParams()
            .setSpeed(rate)
            .setPitch(1f)
            .setAudioFallbackMode(PlaybackParams.AUDIO_FALLBACK_MODE_FAIL)
        appliedRate = rate
    }

    override fun setVolume(gain: Float) = media.setVolume(gain, gain)
    override fun setSurface(surface: Surface?) = media.setSurface(surface)
    override fun release() = media.release()
}
