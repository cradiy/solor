package dev.solor.android

import android.content.Context
import android.net.Uri
import android.os.Looper
import android.view.Surface
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.SeekParameters
import java.io.File
import kotlin.math.roundToInt

@UnstableApi
internal fun createVideoEngine(context: Context, looper: Looper, events: PlaybackEvents): PlaybackEngine =
    Media3VideoEngine(context, looper, events)

@UnstableApi
private class Media3VideoEngine(
    context: Context,
    looper: Looper,
    private val events: PlaybackEvents,
) : PlaybackEngine, Player.Listener {
    private val media = ExoPlayer.Builder(context)
        .setLooper(looper)
        .setAudioAttributes(AudioAttributes.DEFAULT, false)
        .build()
    private var preparing = false
    private var seeking = false

    override val position get() = media.currentPosition
    override val duration get() = media.duration.takeUnless { it == C.TIME_UNSET } ?: -1L

    init {
        media.addListener(this)
    }

    override fun open(location: String, document: Boolean) {
        val uri = if (document) Uri.parse(location) else Uri.fromFile(File(location))
        media.setMediaItem(MediaItem.fromUri(uri))
    }

    override fun prepare() {
        preparing = true
        media.prepare()
    }

    override fun play(rate: Float) {
        if (media.playbackState == Player.STATE_ENDED) media.seekToDefaultPosition()
        setRate(rate)
        media.play()
    }

    override fun pause() = media.pause()
    override fun stop() {
        seeking = false
        media.stop()
        media.seekToDefaultPosition()
    }

    override fun seek(position: Long, preview: Boolean) {
        seeking = true
        media.setSeekParameters(if (preview) SeekParameters.CLOSEST_SYNC else SeekParameters.EXACT)
        media.seekTo(position)
    }

    override fun setRate(rate: Float) = media.setPlaybackSpeed(rate)
    override fun setVolume(gain: Float) { media.volume = gain }
    override fun setSurface(surface: Surface?) = media.setVideoSurface(surface)
    override fun release() {
        media.removeListener(this)
        media.release()
    }

    override fun onEvents(player: Player, changes: Player.Events) {
        val state = player.playbackState
        val stateChanged = changes.contains(Player.EVENT_PLAYBACK_STATE_CHANGED)
        if (preparing && state == Player.STATE_READY) {
            preparing = false
            if (!player.isCurrentMediaItemSeekable) events.unseekable()
            events.prepared()
        } else if (seeking && (state == Player.STATE_READY || state == Player.STATE_ENDED) &&
            (stateChanged || changes.contains(Player.EVENT_POSITION_DISCONTINUITY))
        ) {
            seeking = false
            events.seekCompleted()
        }
        if (stateChanged && state == Player.STATE_ENDED) events.completed()
    }

    override fun onVideoSizeChanged(size: VideoSize) {
        events.videoSizeChanged((size.width * size.pixelWidthHeightRatio).roundToInt(), size.height)
    }

    override fun onPlayerError(error: PlaybackException) {
        events.failed("Android video playback failed (${error.errorCodeName})")
    }
}
