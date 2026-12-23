package dev.solor.android

import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

internal data class NotificationReply(val channel: String, val id: String, val action: String, val text: String)

internal class NotificationReplies(private val context: Context) {
    // One outstanding reply per channel. Reopening a channel invalidates callbacks
    // posted to its previous consumer, without acknowledging the pending row.
    private class Delivery(var row: Long? = null)
    private val channels = mutableMapOf<String, Delivery>()

    fun open(channel: String) {
        channels[channel] = Delivery()
        read(channel)
    }

    fun received(channel: String) {
        val row = channels[channel]?.row ?: return
        channels[channel] = Delivery()
        read(channel, row)
    }

    fun read(channel: String, consumed: Long? = null) {
        val delivery = channels[channel] ?: return
        if (delivery.row != null) return
        io.execute {
            try {
                val file = path(context)
                if (!file.exists()) return@execute
                withDatabase(file) { db ->
                    if (consumed != null) db.delete("replies", "seq = ?", arrayOf(consumed.toString()))
                    db.rawQuery(
                        "SELECT seq, notification, action, text FROM replies WHERE channel = ? ORDER BY seq LIMIT 1",
                        arrayOf(channel),
                    ).use { cursor ->
                        if (!cursor.moveToFirst()) return@execute
                        val row = cursor.getLong(0)
                        val reply = NotificationReply(channel, cursor.getString(1), cursor.getString(2), cursor.getString(3))
                        main.post {
                            if (channels[channel] === delivery && delivery.row == null &&
                                SystemNotifications.deliverReply(this, reply)
                            ) delivery.row = row
                        }
                    }
                }
            } catch (error: Exception) {
                Log.e("Solor", "Cannot read notification replies", error)
            }
        }
    }

    companion object {
        private val main = Handler(Looper.getMainLooper())
        private val io = ThreadPoolExecutor(0, 1, 15, TimeUnit.SECONDS, LinkedBlockingQueue<Runnable>())
        private fun path(context: Context) = File(context.noBackupFilesDir, "solor-notification-replies.db")

        private inline fun withDatabase(file: File, action: (SQLiteDatabase) -> Unit) {
            SQLiteDatabase.openOrCreateDatabase(file, null).use { db ->
                db.execSQL(
                    "CREATE TABLE IF NOT EXISTS replies " +
                        "(seq INTEGER PRIMARY KEY, channel TEXT, notification TEXT, action TEXT, text TEXT)"
                )
                db.execSQL("CREATE INDEX IF NOT EXISTS by_channel ON replies(channel, seq)")
                action(db)
            }
        }

        // A broadcast can start a process with no Activity or native library.
        fun save(context: Context, reply: NotificationReply, result: BroadcastReceiver.PendingResult) {
            io.execute {
                try {
                    withDatabase(path(context)) { db ->
                        db.insertOrThrow("replies", null, ContentValues().apply {
                            put("channel", reply.channel)
                            put("notification", reply.id)
                            put("action", reply.action)
                            put("text", reply.text)
                        })
                    }
                } catch (error: Exception) {
                    Log.e("Solor", "Cannot save notification reply", error)
                    result.finish()
                    return@execute
                }
                try {
                    val tag = notificationUri(context, reply.channel, reply.id).build()
                    context.getSystemService(NotificationManager::class.java).cancel(tag.toString(), 0)
                } catch (error: Exception) {
                    Log.e("Solor", "Cannot close replied notification", error)
                } finally {
                    main.post { SystemNotifications.replySaved(reply.channel) }
                    result.finish()
                }
            }
        }
    }
}
