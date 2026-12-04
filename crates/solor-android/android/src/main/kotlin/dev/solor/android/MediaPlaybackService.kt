package dev.solor.android

import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

/** Keeps the application's active media session in the foreground while it plays. */
class MediaPlaybackService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val starting = pending
        pending = null
        if (starting == null) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        val desired = request
        val next = desired ?: starting
        val retained = if (desired == null) starting.owner.visibleNotification() else null
        if (retained != null) next.notification = retained
        // A start cancelled before delivery still needs foreground promotion before stopping.
        service = this
        if (promote(next)) {
            if (desired == null) finish(keepNotification = retained != null)
        } else {
            next.owner.restoreStandaloneNotification()
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        if (service === this) {
            request?.audio?.pauseAll()
            finish()
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        if (service === this) {
            service = null
            val previous = clearRequest()
            previous?.owner?.restoreStandaloneNotification()
        }
        super.onDestroy()
    }

    private fun promote(next: Request): Boolean {
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(next.owner.notificationId, next.notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            } else {
                startForeground(next.owner.notificationId, next.notification)
            }
        } catch (error: RuntimeException) {
            Log.w("Solor", "Could not promote Android media playback service", error)
            finish(keepNotification = next.owner.visibleNotification() != null)
            return false
        }
        if (request === next) {
            next.audio.setBackground(AudioPlaybackHost.Background.READY)
            val ready = next.onReady
            next.onReady = null
            ready?.invoke()
        }
        return true
    }

    private fun finish(keepNotification: Boolean = false) {
        if (service === this) service = null
        clearRequest()
        stopForeground(if (keepNotification) STOP_FOREGROUND_DETACH else STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private class Request(
        val owner: MediaNotification,
        val audio: AudioPlaybackHost,
        var notification: Notification,
        var onReady: (() -> Unit)?,
    )

    companion object {
        // The service, notification callbacks, and requests are confined to the main Looper.
        private var service: MediaPlaybackService? = null
        private var pending: Request? = null
        private var request: Request? = null

        internal fun publish(
            context: Context,
            owner: MediaNotification,
            audio: AudioPlaybackHost,
            notification: Notification,
            onReady: (() -> Unit)? = null,
        ) {
            val previous = request
            val next = if (previous?.owner === owner) {
                previous.notification = notification
                if (onReady != null) previous.onReady = onReady
                previous
            } else {
                Request(owner, audio, notification, onReady)
            }
            request = next
            if (previous != null && previous.audio !== audio) {
                previous.audio.setBackground(AudioPlaybackHost.Background.INACTIVE)
            }
            service?.let {
                if (!it.promote(next)) owner.restoreStandaloneNotification()
                if (previous != null && previous.owner !== owner) {
                    previous.owner.restoreStandaloneNotification()
                }
                return
            }

            audio.setBackground(AudioPlaybackHost.Background.STARTING)
            if (pending != null) return
            pending = next
            try {
                checkNotNull(context.startForegroundService(Intent(context, MediaPlaybackService::class.java))) {
                    "Android media playback service is not declared"
                }
            } catch (error: RuntimeException) {
                Log.w("Solor", "Could not start Android media playback service", error)
                pending = null
                clearRequest()
                owner.restoreStandaloneNotification()
            }
        }

        internal fun owns(owner: MediaNotification): Boolean = request?.owner === owner

        internal fun isForeground(owner: MediaNotification): Boolean = service != null && owns(owner)

        internal fun release(owner: MediaNotification, keepNotification: Boolean = false) {
            if (!owns(owner)) return
            val active = service
            if (active != null) active.finish(keepNotification) else clearRequest()
        }

        private fun clearRequest(): Request? {
            val previous = request
            request = null
            previous?.audio?.setBackground(AudioPlaybackHost.Background.INACTIVE)
            return previous
        }
    }
}
