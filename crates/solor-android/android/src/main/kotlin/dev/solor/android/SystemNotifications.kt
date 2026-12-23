package dev.solor.android

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import java.lang.ref.WeakReference
import java.util.UUID

internal fun notificationUri(context: Context, channel: String, id: String): Uri.Builder = Uri.Builder()
    .scheme("solor-notification").authority(context.packageName)
    .appendPath(channel).appendPath(id)

internal class SystemNotifications(private val activity: SolorActivity) {
    private val replies = NotificationReplies(activity.applicationContext)
    private val manager = activity.getSystemService(NotificationManager::class.java)
    private val preferences = activity.getSharedPreferences("solor.notifications", Context.MODE_PRIVATE)
    // The launcher Activity is exported. Accept only intents issued by this installation.
    private val key by lazy {
        preferences.getString("key", null) ?: UUID.randomUUID().toString().also {
            preferences.edit().putString("key", it).apply()
        }
    }

    companion object {
        const val OPEN = "dev.solor.android.NOTIFICATION_OPEN"
        private var current = WeakReference<SystemNotifications>(null)

        fun dismissed(intent: Intent) {
            val parts = intent.data?.pathSegments ?: return
            if (parts.size == 2 && current.get() != null) {
                Bridge.notificationEvent(parts[0], parts[1], null, true)
            }
        }

        fun replySaved(channel: String) {
            current.get()?.replies?.read(channel)
        }

        fun deliverReply(source: NotificationReplies, reply: NotificationReply): Boolean =
            current.get()?.replies === source && Bridge.notificationReply(reply.channel, reply.id, reply.action, reply.text)
    }

    fun open(channel: String, name: String) {
        manager.createNotificationChannel(NotificationChannel(channel, name, NotificationManager.IMPORTANCE_DEFAULT))
        current = WeakReference(this)
        replies.open(channel)
    }

    fun replyReceived(channel: String) = replies.received(channel)

    fun permission(channel: String): Int {
        if (manager.getNotificationChannel(channel)?.importance == NotificationManager.IMPORTANCE_NONE) return 1
        if (Build.VERSION.SDK_INT >= 33 &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return if (preferences.getBoolean("requested", false)) 3 else 2
        return if (manager.areNotificationsEnabled()) 0 else 1
    }

    fun permissionRequested() {
        preferences.edit().putBoolean("requested", true).apply()
    }

    private fun activation(channel: String, id: String, action: String? = null): PendingIntent {
        val data = notificationUri(activity, channel, id)
        if (action != null) data.appendPath(action)
        val intent = Intent(activity, activity.javaClass)
            .setAction(OPEN).setData(data.build()).putExtra("key", key)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        return PendingIntent.getActivity(activity, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    private fun reply(channel: String, id: String, action: String): PendingIntent {
        val intent = Intent(activity, NotificationReceiver::class.java)
            .setAction(NotificationReceiver.REPLY)
            .setData(notificationUri(activity, channel, id).appendPath(action).build())
        // RemoteInput needs to attach the user's text to this explicit broadcast.
        val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        return PendingIntent.getBroadcast(activity, 0, intent, mutable)
    }

    fun receive(intent: Intent, deliver: (() -> Unit) -> Unit) {
        if (intent.getStringExtra("key") != key) return
        val parts = intent.data?.pathSegments ?: return
        if (parts.size !in 2..3) return
        remove(parts[0], parts[1])
        deliver { Bridge.notificationEvent(parts[0], parts[1], parts.getOrNull(2), false) }
    }

    fun show(
        channel: String, id: String, title: String, body: String, icon: String,
        actions: Array<String?>, silent: Boolean, progress: Int,
    ) {
        check(permission(channel) == 0) { "Notifications are disabled for this channel" }
        val tag = notificationUri(activity, channel, id).build()
        val delete = Intent(activity, NotificationReceiver::class.java).setData(tag)
        val drawable = if (icon.isEmpty()) 0 else
            activity.resources.getIdentifier(icon, "drawable", activity.packageName)
        val smallIcon = drawable.takeIf { it != 0 }
            ?: activity.applicationInfo.icon.takeIf { it != 0 }
            ?: android.R.drawable.sym_def_app_icon
        val builder = Notification.Builder(activity, channel)
            .setSmallIcon(smallIcon)
            .setContentTitle(title).setContentText(body)
            .setStyle(Notification.BigTextStyle().bigText(body))
            .setContentIntent(activation(channel, id))
            .setDeleteIntent(PendingIntent.getBroadcast(activity, 0, delete, PendingIntent.FLAG_IMMUTABLE))
            .setAutoCancel(true)
        if (progress >= 0) builder.setProgress(100, progress, false)
        if (silent) {
            builder.setGroup("solor.silent").setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY)
        }
        for (i in actions.indices step 3) {
            val key = requireNotNull(actions[i])
            val hint = actions[i + 2]
            val intent = if (hint == null) activation(channel, id, key) else reply(channel, id, key)
            val action = Notification.Action.Builder(null, actions[i + 1], intent)
            if (hint != null) {
                action.addRemoteInput(RemoteInput.Builder(NotificationReceiver.TEXT).setLabel(hint).build())
                if (Build.VERSION.SDK_INT >= 28) action.setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY)
            }
            builder.addAction(action.build())
        }
        manager.notify(tag.toString(), 0, builder.build())
    }

    fun remove(channel: String, id: String) {
        manager.cancel(notificationUri(activity, channel, id).build().toString(), 0)
    }
}

class NotificationReceiver : BroadcastReceiver() {
    companion object {
        const val REPLY = "dev.solor.android.NOTIFICATION_REPLY"
        const val TEXT = "solor.reply"
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != REPLY) return SystemNotifications.dismissed(intent)
        val uri = intent.data ?: return
        val parts = uri.pathSegments
        if (parts.size != 3) return
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(TEXT)?.toString() ?: return
        val reply = NotificationReply(parts[0], parts[1], parts[2], text)
        NotificationReplies.save(context.applicationContext, reply, goAsync())
    }
}
