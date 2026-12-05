package dev.solor.android

import android.app.Activity
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.InputStream
import java.io.IOException
import java.io.OutputStream
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Method
import java.util.Locale

internal class FilePicker(private val activity: Activity) {
    private data class Request(val token: Long, val code: Int, val writable: Boolean, val directory: Boolean)
    private var pending: Request? = null

    fun request(token: Long, multiple: Boolean, writable: Boolean, extensions: Array<String>) {
        val inferredTypes = extensions.map {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(it.lowercase(Locale.ROOT))
        }
        val mimeTypes = if (inferredTypes.any { it == null }) emptyList() else inferredTypes.filterNotNull().distinct()
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addFlags(DocumentGrants.modes(writable))
            addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            type = mimeTypes.singleOrNull() ?: "*/*"
            if (mimeTypes.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, mimeTypes.toTypedArray())
            if (multiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        launch(token, intent, writable)
    }

    fun save(token: Long, name: String) {
        val extension = name.substringAfterLast('.', "").lowercase(Locale.ROOT)
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addFlags(DocumentGrants.modes(writable = true))
            addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, name)
        }
        launch(token, intent, writable = true)
    }

    fun directory(token: Long, writable: Boolean) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(DocumentGrants.modes(writable) or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            addFlags(Intent.FLAG_GRANT_PREFIX_URI_PERMISSION)
        }
        launch(token, intent, writable, directory = true)
    }

    @Suppress("DEPRECATION")
    private fun launch(token: Long, intent: Intent, writable: Boolean, directory: Boolean = false) {
        check(pending == null) { "Another Android file picker is already open" }
        check(!activity.isFinishing && !activity.isDestroyed) { "The file picker Activity is closing" }
        val request = Request(token, token.toInt() and Int.MAX_VALUE, writable, directory)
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
        val documents: Array<out Any> = try {
            check(resultCode == Activity.RESULT_OK) { "Android file selection failed" }
            val resolver = activity.applicationContext.contentResolver
            val flags = data?.flags ?: 0
            val granted = flags and DocumentGrants.modes(request.writable)
            val persistable = if ((flags and Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION) != 0) granted else 0
            if (request.directory) {
                val tree = requireNotNull(data?.data) { "Android directory picker returned no URI" }
                val writable = granted == DocumentGrants.modes(writable = true)
                arrayOf(AndroidDirectory(resolver, tree, persistable, writable))
            } else {
                val files = linkedSetOf<Uri>()
                data?.clipData?.let { clip ->
                    for (index in 0 until clip.itemCount) files.add(requireNotNull(clip.getItemAt(index).uri))
                }
                data?.data?.let(files::add)
                require(files.isNotEmpty() && files.all { it.scheme == ContentResolver.SCHEME_CONTENT }) {
                    "Android file picker returned no readable document URIs"
                }
                val writable = (granted and Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0
                files.map { AndroidDocument(resolver, it, persistable, writable) }.toTypedArray()
            }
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
    private val offeredPersistentModes: Int,
    private val grantedWrite: Boolean,
) {
    fun providerUrl(): String = uri.toString()

    fun persist(writable: Boolean) = DocumentGrants.persist(resolver, uri, writable, offeredPersistentModes)

    fun canTrash(): Boolean {
        val api = trashApi ?: return false
        return (mutationFlags() and api.flag) != 0
    }

    fun trash() {
        val api = trashApi ?: throw UnsupportedOperationException("Android document trash requires API 37")
        requireMutation(api.flag, "moving to trash")
        val result = try {
            api.move.invoke(null, resolver, uri)
        } catch (error: InvocationTargetException) {
            throw error.targetException
        }
        if (result == null) {
            throw IOException("The Android document provider could not move the file to trash")
        }
    }

    private data class TrashApi(val flag: Int, val move: Method)

    private companion object {
        // Resolve the API 37 entry points on the device independently of compileSdk.
        val trashApi: TrashApi? by lazy {
            if (Build.VERSION.SDK_INT < 37) return@lazy null
            try {
                TrashApi(
                    Document::class.java.getField("FLAG_SUPPORTS_TRASH").getInt(null),
                    DocumentsContract::class.java.getMethod("trashDocument", ContentResolver::class.java, Uri::class.java),
                )
            } catch (_: ReflectiveOperationException) {
                null
            }
        }
    }

    fun canRename(): Boolean = (mutationFlags() and Document.FLAG_SUPPORTS_RENAME) != 0

    fun canDelete(): Boolean = (mutationFlags() and Document.FLAG_SUPPORTS_DELETE) != 0

    fun rename(name: String): AndroidDocument {
        requireMutation(Document.FLAG_SUPPORTS_RENAME, "renaming")
        val persistable = if (DocumentsContract.isTreeUri(uri)) {
            offeredPersistentModes
        } else {
            offeredPersistentModes or DocumentGrants.persistedModes(resolver, uri)
        }
        val renamed = DocumentsContract.renameDocument(resolver, uri, name)
            ?: throw IOException("The Android document provider could not rename the file")
        return AndroidDocument(resolver, renamed, persistable, grantedWrite)
    }

    fun delete() {
        requireMutation(Document.FLAG_SUPPORTS_DELETE, "deletion")
        if (!DocumentsContract.deleteDocument(resolver, uri)) {
            throw IOException("The Android document provider could not delete the file")
        }
    }

    private fun mutationFlags(): Int {
        if (!grantedWrite) return 0
        val columns = arrayOf(Document.COLUMN_FLAGS, Document.COLUMN_MIME_TYPE)
        return resolver.query(uri, columns, null, null, null)?.use { row ->
            if (!row.moveToFirst()) return@use 0
            val mime = row.getColumnIndex(Document.COLUMN_MIME_TYPE)
            val flags = row.getColumnIndex(Document.COLUMN_FLAGS)
            if (mime < 0 || flags < 0 || row.isNull(mime) || row.getString(mime) == Document.MIME_TYPE_DIR) {
                return@use 0
            }
            row.getInt(flags)
        } ?: 0
    }

    private fun requireMutation(flag: Int, operation: String) {
        if (!grantedWrite) throw SecurityException("The Android document is read-only")
        if ((mutationFlags() and flag) == 0) {
            throw UnsupportedOperationException("The Android document provider does not support $operation for this file")
        }
    }

    fun metadata(): AndroidDocumentMetadata {
        var name = uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotEmpty() } ?: "Document"
        var size = -1L
        var modified = -1L
        var writable = false
        resolver.query(uri, null, null, null, null)?.use { row ->
            if (row.moveToFirst()) {
                val nameColumn = row.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeColumn = row.getColumnIndex(OpenableColumns.SIZE)
                val modifiedColumn = row.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
                val flagsColumn = row.getColumnIndex(DocumentsContract.Document.COLUMN_FLAGS)
                if (nameColumn >= 0) name = row.getString(nameColumn)?.takeIf { it.isNotEmpty() } ?: name
                if (sizeColumn >= 0 && !row.isNull(sizeColumn)) size = row.getLong(sizeColumn)
                if (modifiedColumn >= 0 && !row.isNull(modifiedColumn)) {
                    modified = row.getLong(modifiedColumn).takeIf { it > 0 } ?: -1L
                }
                writable = grantedWrite && flagsColumn >= 0 &&
                    (row.getInt(flagsColumn) and DocumentsContract.Document.FLAG_SUPPORTS_WRITE) != 0
            }
        }
        return AndroidDocumentMetadata(name, size, modified, resolver.getType(uri), writable)
    }

    fun openRead(): InputStream =
        checkNotNull(resolver.openInputStream(uri)) { "Android document provider returned no stream" }

    fun openWrite(): OutputStream {
        if (!grantedWrite) throw SecurityException("The Android document is read-only")
        return checkNotNull(resolver.openOutputStream(uri, "wt")) { "Android document provider returned no output stream" }
    }
}

internal data class AndroidDocumentMetadata(
    val name: String,
    val size: Long,
    val modified: Long,
    val mimeType: String?,
    val writable: Boolean,
)
