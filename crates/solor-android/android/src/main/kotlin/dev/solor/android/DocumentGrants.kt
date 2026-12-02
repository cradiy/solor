package dev.solor.android

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import java.io.FileNotFoundException

internal object DocumentGrants {
    private const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION
    private const val WRITE = Intent.FLAG_GRANT_WRITE_URI_PERMISSION

    fun modes(writable: Boolean): Int = if (writable) READ or WRITE else READ

    private fun persistedModes(resolver: ContentResolver, uri: Uri): Int {
        val permission = resolver.persistedUriPermissions.firstOrNull { it.uri == uri } ?: return 0
        return (if (permission.isReadPermission) READ else 0) or
            (if (permission.isWritePermission) WRITE else 0)
    }

    @Synchronized
    fun persist(resolver: ContentResolver, uri: Uri, writable: Boolean, offered: Int) {
        val missing = modes(writable) and persistedModes(resolver, uri).inv()
        if (missing == 0) return
        if ((offered and missing) != missing) {
            throw UnsupportedOperationException("The provider did not offer the requested persistent access")
        }
        resolver.takePersistableUriPermission(uri, missing)
    }

    @Synchronized
    fun requireAccess(resolver: ContentResolver, uri: Uri, writable: Boolean) {
        val required = modes(writable)
        if ((persistedModes(resolver, uri) and required) != required) {
            throw SecurityException("The document's persistent grant is unavailable")
        }
    }

    @Synchronized
    fun release(resolver: ContentResolver, uri: Uri, writable: Boolean) {
        val held = persistedModes(resolver, uri) and modes(writable)
        if (held != 0) resolver.releasePersistableUriPermission(uri, held)
    }
}

internal class AndroidDocumentStore(private val context: Context) {
    private val resolver = context.contentResolver

    fun filesDirectory(): String = context.filesDir.absolutePath

    fun cacheDirectory(): String = context.cacheDir.absolutePath

    fun restoreFile(value: String, writable: Boolean): AndroidDocument {
        val uri = bookmarkUri(value)
        DocumentGrants.requireAccess(resolver, uri, writable)
        val stream = resolver.openInputStream(uri) ?: throw FileNotFoundException("The Android document is unavailable")
        stream.close()
        return AndroidDocument(resolver, uri, 0, writable)
    }

    fun releaseFile(value: String, writable: Boolean) = DocumentGrants.release(resolver, bookmarkUri(value), writable)

    fun restoreDirectory(value: String, writable: Boolean): AndroidDirectory {
        val uri = directoryUri(value)
        DocumentGrants.requireAccess(resolver, uri, writable)
        return AndroidDirectory(resolver, uri, 0, writable)
    }

    fun releaseDirectory(value: String, writable: Boolean) = DocumentGrants.release(resolver, directoryUri(value), writable)

    private fun directoryUri(value: String): Uri = bookmarkUri(value).also {
        require(DocumentsContract.isTreeUri(it)) { "Invalid Android directory bookmark" }
    }

    private fun bookmarkUri(value: String): Uri {
        require(!value.contains('\u0000')) { "Invalid Android document bookmark" }
        return Uri.parse(value).also {
            require(it.scheme == ContentResolver.SCHEME_CONTENT && !it.authority.isNullOrEmpty()) {
                "Invalid Android document bookmark"
            }
        }
    }
}
