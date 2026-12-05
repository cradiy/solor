package dev.solor.android

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Parcelable
import android.util.Log

internal class IncomingShare private constructor(
    private val text: String?,
    private val mimeType: String?,
    private val files: Array<AndroidDocument>,
) {
    fun deliver() = Bridge.receiveShare(text, mimeType, files)

    companion object {
        @Suppress("DEPRECATION")
        fun read(intent: Intent, resolver: ContentResolver): IncomingShare? {
            val uris = linkedSetOf<Uri>()
            fun add(value: Any?) {
                if (value is Uri && value.scheme == ContentResolver.SCHEME_CONTENT && !value.authority.isNullOrEmpty()) {
                    uris.add(value)
                }
            }

            try {
                when (intent.action) {
                    Intent.ACTION_SEND -> add(intent.getParcelableExtra<Parcelable>(Intent.EXTRA_STREAM))
                    Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Parcelable>(Intent.EXTRA_STREAM)?.forEach(::add)
                    else -> return null
                }
                val clip = intent.clipData
                if (clip != null) {
                    for (index in 0 until clip.itemCount) add(clip.getItemAt(index).uri)
                }
                val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.takeIf { it.isNotEmpty() }
                if (text == null && uris.isEmpty()) return null
                val files = uris.map { AndroidDocument(resolver, it, offeredPersistentModes = 0, grantedWrite = false) }
                return IncomingShare(text, intent.type, files.toTypedArray())
            } catch (error: RuntimeException) {
                Log.w("Solor", "Unable to parse Android share", error)
                return null
            }
        }
    }
}
