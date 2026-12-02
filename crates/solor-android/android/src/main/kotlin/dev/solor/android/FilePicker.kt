package dev.solor.android

import android.app.Activity
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.InputStream
import java.io.OutputStream
import java.util.Locale

internal class FilePicker(private val activity: Activity) {
    private data class Request(val token: Long, val code: Int, val saving: Boolean)
    private var pending: Request? = null

    fun request(token: Long, multiple: Boolean, extensions: Array<String>) {
        val inferredTypes = extensions.map {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(it.lowercase(Locale.ROOT))
        }
        val mimeTypes = if (inferredTypes.any { it == null }) emptyList() else inferredTypes.filterNotNull().distinct()
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            type = mimeTypes.singleOrNull() ?: "*/*"
            if (mimeTypes.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, mimeTypes.toTypedArray())
            if (multiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        launch(token, intent, saving = false)
    }

    fun save(token: Long, name: String) {
        val extension = name.substringAfterLast('.', "").lowercase(Locale.ROOT)
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, name)
        }
        launch(token, intent, saving = true)
    }

    @Suppress("DEPRECATION")
    private fun launch(token: Long, intent: Intent, saving: Boolean) {
        check(pending == null) { "Another Android file picker is already open" }
        check(!activity.isFinishing && !activity.isDestroyed) { "The file picker Activity is closing" }
        val request = Request(token, token.toInt() and Int.MAX_VALUE, saving)
        pending = request
        try {
            activity.startActivityForResult(intent, request.code)
        } catch (error: RuntimeException) {
            pending = null
            throw error
        }
    }

    fun complete(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        val request = pending ?: return false
        if (request.code != requestCode) return false
        val picked = request.token
        pending = null
        if (resultCode == Activity.RESULT_CANCELED) {
            Bridge.filePickerResult(picked, null, null)
            return true
        }
        val documents = try {
            check(resultCode == Activity.RESULT_OK) { "Android file selection failed" }
            val files = linkedSetOf<Uri>()
            data?.clipData?.let { clip ->
                for (index in 0 until clip.itemCount) files.add(requireNotNull(clip.getItemAt(index).uri))
            }
            data?.data?.let(files::add)
            require(files.isNotEmpty() && files.all { it.scheme == ContentResolver.SCHEME_CONTENT }) {
                "Android file picker returned no readable document URIs"
            }
            val resolver = activity.applicationContext.contentResolver
            val flags = data?.flags ?: 0
            val required = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
            val persistableRead = (flags and required) == required
            val writable = request.saving && (flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0
            files.map { AndroidDocument(resolver, it, persistableRead, writable) }.toTypedArray()
        } catch (error: RuntimeException) {
            Bridge.filePickerResult(picked, null, error.message ?: "Invalid Android file selection")
            return true
        }
        Bridge.filePickerResult(picked, documents, null)
        return true
    }
}

internal class AndroidDocument(
    private val resolver: ContentResolver,
    private val uri: Uri,
    private val offeredPersistentRead: Boolean,
    private val writable: Boolean = false,
) {
    fun providerUrl(): String = uri.toString()

    fun persistRead() = DocumentGrants.persistRead(resolver, uri, offeredPersistentRead)

    fun metadata(): AndroidDocumentMetadata {
        var name = uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotEmpty() } ?: "Document"
        var size = -1L
        var modified = -1L
        resolver.query(uri, null, null, null, null)?.use { row ->
            if (row.moveToFirst()) {
                val nameColumn = row.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeColumn = row.getColumnIndex(OpenableColumns.SIZE)
                val modifiedColumn = row.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
                if (nameColumn >= 0) name = row.getString(nameColumn)?.takeIf { it.isNotEmpty() } ?: name
                if (sizeColumn >= 0 && !row.isNull(sizeColumn)) size = row.getLong(sizeColumn)
                if (modifiedColumn >= 0 && !row.isNull(modifiedColumn)) {
                    modified = row.getLong(modifiedColumn).takeIf { it > 0 } ?: -1L
                }
            }
        }
        return AndroidDocumentMetadata(name, size, modified, resolver.getType(uri))
    }

    fun openRead(): InputStream =
        checkNotNull(resolver.openInputStream(uri)) { "Android document provider returned no stream" }

    fun canWrite(): Boolean = writable

    fun openWrite(): OutputStream {
        if (!writable) throw SecurityException("The Android document is read-only")
        return checkNotNull(resolver.openOutputStream(uri, "wt")) { "Android document provider returned no output stream" }
    }
}

internal data class AndroidDocumentMetadata(
    val name: String,
    val size: Long,
    val modified: Long,
    val mimeType: String?,
)
