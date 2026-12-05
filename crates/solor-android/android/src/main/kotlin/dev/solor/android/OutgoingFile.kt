package dev.solor.android

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import java.io.File

internal data class OutgoingFile(val uri: Uri, val mime: String) {
    companion object {
        fun prepare(context: Context, source: String): OutgoingFile {
            if (source.startsWith('/')) {
                val file = File(source).canonicalFile
                return OutgoingFile(ShareFileProvider.fileUri(context, file), mimeForName(file.name))
            }
            val uri = Uri.parse(source)
            require(uri.scheme == "content" && !uri.authority.isNullOrEmpty()) {
                "Expected an Android content URI"
            }
            val mime = context.contentResolver.getType(uri) ?: mimeForName(uri.lastPathSegment.orEmpty())
            require(mime != DocumentsContract.Document.MIME_TYPE_DIR) { "Expected a file" }
            return OutgoingFile(uri, mime)
        }
    }
}

internal fun Activity.openSharedFile(file: OutgoingFile): Boolean =
    launchOutgoingIntent(Intent(Intent.ACTION_VIEW).setDataAndType(file.uri, file.mime)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))

internal fun Activity.shareFiles(title: String?, text: String?, files: Array<OutgoingFile>): Boolean {
    val mime = when {
        files.isEmpty() -> "text/plain"
        files.all { it.mime == files[0].mime } -> files[0].mime
        files.all { it.mime.substringBefore('/') == files[0].mime.substringBefore('/') } ->
            "${files[0].mime.substringBefore('/')}/*"
        else -> "*/*"
    }
    val intent = Intent(if (files.size > 1) Intent.ACTION_SEND_MULTIPLE else Intent.ACTION_SEND).setType(mime)
    if (text != null) intent.putExtra(Intent.EXTRA_TEXT, text)
    if (files.isNotEmpty()) {
        if (files.size == 1) {
            intent.putExtra(Intent.EXTRA_STREAM, files[0].uri)
        } else {
            intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(files.map { it.uri }))
        }
        val items = ClipData(null, arrayOf(mime), ClipData.Item(files[0].uri))
        for (index in 1 until files.size) items.addItem(ClipData.Item(files[index].uri))
        intent.clipData = items
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    return launchOutgoingIntent(Intent.createChooser(intent, title))
}

private fun Activity.launchOutgoingIntent(intent: Intent): Boolean = try {
    startActivity(intent)
    true
} catch (_: ActivityNotFoundException) {
    false
}
