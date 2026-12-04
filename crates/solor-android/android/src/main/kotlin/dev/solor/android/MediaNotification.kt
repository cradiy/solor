package dev.solor.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import java.io.IOException
import java.util.UUID

internal class MediaNotificationHost(
    private val context: Context,
    private val audio: AudioPlaybackHost,
) {
    private val sessions = mutableSetOf<MediaNotification>()
    private var closed = false

    fun open(id: Long, name: String, background: Boolean): MediaNotification? {
        if (closed) return null
        check(Build.VERSION.SDK_INT >= 26) { "Android media notifications require API level 26" }
        val backgroundAudio = audio.takeIf { background }
        return MediaNotification(context, id, name, backgroundAudio) { sessions.remove(it) }.also(sessions::add)
    }

    fun close() {
        closed = true
        sessions.toList().forEach { it.close() }
    }
}

internal class MediaNotification(
    private val context: Context,
    private val id: Long,
    name: String,
    private val backgroundAudio: AudioPlaybackHost?,
    private val onClose: (MediaNotification) -> Unit,
) {
    private val token = UUID.randomUUID().toString()
    // A foreground service and a standalone notification update the same untagged record.
    internal val notificationId = nextNotificationId++
    private val handler = Handler(Looper.getMainLooper())
    private val manager = checkNotNull(context.getSystemService(NotificationManager::class.java))
    private val session = MediaSession(context, name)
    private val launchIntent = context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
        PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE)
    }
    private var closed = false
    private var state = PlaybackState.STATE_NONE
    private var actions = 0
    private var title = ""
    private var artist = ""
    private var album = ""
    private var duration = -1L
    private var artwork: Bitmap? = null
    private var artworkGeneration = 0L
    private var decodingArtwork = false
    private var notification: Notification? = null

    init {
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Media playback", NotificationManager.IMPORTANCE_LOW))
        session.setSessionActivity(launchIntent)
        session.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = send(PLAY)
            override fun onPause() = send(PAUSE)
            override fun onStop() = send(STOP)
            override fun onSkipToNext() = send(NEXT)
            override fun onSkipToPrevious() = send(PREVIOUS)
            override fun onSeekTo(pos: Long) = send(SEEK, position = pos)
            override fun onSetPlaybackSpeed(speed: Float) = send(RATE, rate = speed)
            override fun onCustomAction(action: String, extras: Bundle?) {
                if (action == STOP_ACTION) send(STOP)
            }
        }, handler)
        sessions[token] = this
    }

    @Suppress("unused") // Called from Rust.
    fun updateMetadata(title: String, artist: String, album: String, image: ByteArray?, uri: String?) {
        if (closed) return
        this.title = title
        this.artist = artist
        this.album = album
        artwork = null
        val generation = ++artworkGeneration
        if (decodingArtwork) artworkHandler.removeCallbacksAndMessages(this)
        decodingArtwork = image != null || uri != null
        refreshMetadata()
        refreshNotification()
        if (!decodingArtwork) return

        artworkHandler.postAtTime({
            val bitmap = decodeArtwork(image, uri)
            handler.post {
                if (!closed && generation == artworkGeneration) {
                    decodingArtwork = false
                    artwork = bitmap
                    if (bitmap != null) {
                        refreshMetadata()
                        refreshNotification()
                    }
                }
            }
        }, this, SystemClock.uptimeMillis())
    }

    @Suppress("unused") // Called from Rust.
    fun updateState(phase: Int, actions: Int, position: Long, duration: Long, rate: Float) {
        if (closed) return
        val nextState = when (phase) {
            1 -> PlaybackState.STATE_PAUSED
            2 -> PlaybackState.STATE_PLAYING
            else -> PlaybackState.STATE_STOPPED
        }
        val wasVisible = visible
        val wasPlaying = playing
        val refresh = state != nextState || this.actions != actions
        state = nextState
        this.actions = actions
        if (this.duration != duration) {
            this.duration = duration
            refreshMetadata()
        }

        val builder = PlaybackState.Builder()
            .setState(state, position, if (playing) rate else 0f, SystemClock.elapsedRealtime())
        var nativeActions = 0L
        if (visible) {
            if (has(PLAY)) nativeActions = nativeActions or PlaybackState.ACTION_PLAY
            if (has(PAUSE)) nativeActions = nativeActions or PlaybackState.ACTION_PAUSE
            if (has(PLAY) && has(PAUSE)) nativeActions = nativeActions or PlaybackState.ACTION_PLAY_PAUSE
            if (has(SEEK)) nativeActions = nativeActions or PlaybackState.ACTION_SEEK_TO
            if (has(NEXT)) nativeActions = nativeActions or PlaybackState.ACTION_SKIP_TO_NEXT
            if (has(PREVIOUS)) nativeActions = nativeActions or PlaybackState.ACTION_SKIP_TO_PREVIOUS
            if (has(RATE)) nativeActions = nativeActions or PlaybackState.ACTION_SET_PLAYBACK_SPEED
            if (has(STOP)) {
                nativeActions = nativeActions or PlaybackState.ACTION_STOP
                builder.addCustomAction(STOP_ACTION, "Stop", android.R.drawable.ic_menu_close_clear_cancel)
            }
        }
        session.setPlaybackState(builder.setActions(nativeActions).build())
        if (visible != wasVisible) session.isActive = visible
        if (backgroundAudio != null && (!visible || wasPlaying && !playing)) {
            MediaPlaybackService.release(this, keepNotification = visible)
        }
        if (refresh) {
            if (visible) {
                refreshNotification()
            } else if (wasVisible) {
                notification = null
                manager.cancel(notificationId)
            }
        }
    }

    fun close() {
        if (closed) return
        closed = true
        if (backgroundAudio != null) MediaPlaybackService.release(this)
        sessions.remove(token)
        if (decodingArtwork) artworkHandler.removeCallbacksAndMessages(this)
        handler.removeCallbacksAndMessages(null)
        notification = null
        manager.cancel(notificationId)
        session.isActive = false
        session.setCallback(null)
        session.release()
        artwork = null
        onClose(this)
    }

    private val playing get() = state == PlaybackState.STATE_PLAYING
    private val visible get() = playing || state == PlaybackState.STATE_PAUSED
    private fun has(action: Int) = actions and action != 0

    private fun send(action: Int, position: Long = 0, rate: Float = 0f) {
        if (closed || !visible || !has(action)) return
        val audio = backgroundAudio
        if (action == PLAY && audio != null && !audio.canPlay) {
            val current = notification ?: return
            MediaPlaybackService.publish(context, this, audio, current) {
                if (!closed && visible && has(PLAY)) {
                    Bridge.mediaNotificationCommand(id, PLAY, 0, 0f)
                }
            }
            return
        }
        if (audio != null && !playing && (action == PAUSE || action == STOP)) {
            MediaPlaybackService.release(this, keepNotification = true)
            restoreStandaloneNotification()
        }
        Bridge.mediaNotificationCommand(id, action, position, rate)
    }

    private fun refreshMetadata() {
        val metadata = MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, title)
        if (artist.isNotEmpty()) metadata.putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
        if (album.isNotEmpty()) metadata.putString(MediaMetadata.METADATA_KEY_ALBUM, album)
        if (duration >= 0) metadata.putLong(MediaMetadata.METADATA_KEY_DURATION, duration)
        artwork?.let { metadata.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) }
        session.setMetadata(metadata.build())
    }

    private fun refreshNotification() {
        if (!visible) return
        val builder = Notification.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle(title)
            .setContentText(artist.ifEmpty { album })
            .setContentIntent(launchIntent)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setOngoing(playing)
        if (backgroundAudio != null && Build.VERSION.SDK_INT >= 31) {
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        }
        artwork?.let { builder.setLargeIcon(it) }

        fun button(action: Int, label: String, icon: Int) {
            builder.addAction(Notification.Action.Builder(
                Icon.createWithResource(context, icon), label, pendingAction(action),
            ).build())
        }
        var compact = 0
        if (has(PREVIOUS)) {
            button(PREVIOUS, "Previous", android.R.drawable.ic_media_previous)
            compact++
        }
        if (playing && has(PAUSE)) {
            button(PAUSE, "Pause", android.R.drawable.ic_media_pause)
            compact++
        } else if (!playing && has(PLAY)) {
            button(PLAY, "Play", android.R.drawable.ic_media_play)
            compact++
        }
        if (has(NEXT)) {
            button(NEXT, "Next", android.R.drawable.ic_media_next)
            compact++
        }
        if (has(STOP)) button(STOP, "Stop", android.R.drawable.ic_menu_close_clear_cancel)
        builder.setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken)
            .setShowActionsInCompactView(*IntArray(compact) { it }))
        val built = builder.build()
        notification = built
        val audio = backgroundAudio
        if (audio != null && (playing || MediaPlaybackService.owns(this))) {
            MediaPlaybackService.publish(context, this, audio, built)
            if (MediaPlaybackService.isForeground(this)) return
        }
        restoreStandaloneNotification()
    }

    internal fun visibleNotification(): Notification? =
        notification.takeIf { !closed && visible }

    internal fun restoreStandaloneNotification() {
        visibleNotification()?.let { manager.notify(notificationId, it) }
    }

    private fun pendingAction(action: Int): PendingIntent {
        val intent = Intent(context, MediaNotificationReceiver::class.java)
            .setData(Uri.Builder().scheme("solor-media").authority(context.packageName)
                .appendPath(token).appendPath(notificationId.toString()).appendPath(action.toString()).build())
        return PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }

    private fun decodeArtwork(image: ByteArray?, uri: String?): Bitmap? {
        fun decode(options: BitmapFactory.Options): Bitmap? {
            if (image != null) return BitmapFactory.decodeByteArray(image, 0, image.size, options)
            if (uri == null) return null
            return context.contentResolver.openInputStream(Uri.parse(uri))?.use {
                BitmapFactory.decodeStream(it, null, options)
            }
        }

        return try {
            val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            decode(options)
            if (options.outWidth <= 0 || options.outHeight <= 0) return null
            val target = maxOf(
                context.resources.getDimensionPixelSize(android.R.dimen.notification_large_icon_width),
                context.resources.getDimensionPixelSize(android.R.dimen.notification_large_icon_height),
                1,
            )
            val dimension = maxOf(options.outWidth, options.outHeight)
            options.inSampleSize = 1
            while (dimension / options.inSampleSize / 2 >= target) options.inSampleSize *= 2
            options.inJustDecodeBounds = false
            decode(options)
        } catch (_: IOException) {
            Log.w("Solor", "Could not read Android media artwork")
            null
        } catch (_: SecurityException) {
            Log.w("Solor", "Android denied access to media artwork")
            null
        }
    }

    companion object {
        private const val CHANNEL = "solor.media"
        private var nextNotificationId = 0x534f0000
        private const val STOP_ACTION = "dev.solor.android.media.STOP"
        private const val PLAY = 1
        private const val PAUSE = 2
        private const val STOP = 4
        private const val SEEK = 8
        private const val NEXT = 16
        private const val PREVIOUS = 32
        private const val RATE = 64
        private val sessions = mutableMapOf<String, MediaNotification>()
        private val artworkHandler by lazy {
            Handler(HandlerThread("Solor media artwork").apply { start() }.looper)
        }

        fun receive(context: Context, intent: Intent) {
            val uri = intent.data ?: return
            if (uri.scheme != "solor-media" || uri.authority != context.packageName) return
            val (token, identifier, command) = uri.pathSegments.takeIf { it.size == 3 } ?: return
            val action = command.toIntOrNull() ?: return
            val notificationId = identifier.toIntOrNull() ?: return
            val session = sessions[token]
            if (session != null) {
                if (session.notificationId == notificationId) session.send(action)
            } else if (sessions.values.none { it.notificationId == notificationId }) {
                context.getSystemService(NotificationManager::class.java)?.cancel(notificationId)
            }
        }
    }
}

class MediaNotificationReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = MediaNotification.receive(context, intent)
}
