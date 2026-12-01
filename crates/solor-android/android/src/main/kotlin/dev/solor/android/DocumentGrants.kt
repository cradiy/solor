package dev.solor.android

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import java.io.FileNotFoundException

internal object DocumentGrants {
    private const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION

    private fun hasRead(resolver: ContentResolver, uri: Uri): Boolean =
        resolver.persistedUriPermissions.any { it.isReadPermission && it.uri == uri }

    @Synchronized
    fun persistRead(resolver: ContentResolver, uri: Uri, offered: Boolean) {
        if (hasRead(resolver, uri)) return
        if (!offered) throw UnsupportedOperationException("The provider did not offer persistent read access")
        resolver.takePersistableUriPermission(uri, READ)
    }

    @Synchronized
    fun requireRead(resolver: ContentResolver, uri: Uri) {
        if (!hasRead(resolver, uri)) throw SecurityException("The document's persistent read grant is unavailable")
    }

    @Synchronized
    fun releaseRead(resolver: ContentResolver, uri: Uri) {
        if (hasRead(resolver, uri)) resolver.releasePersistableUriPermission(uri, READ)
    }
}

internal class AndroidDocumentStore(private val context: Context) {
    private val resolver = context.contentResolver

    fun filesDirectory(): String = context.filesDir.absolutePath

    fun cacheDirectory(): String = context.cacheDir.absolutePath

    fun restoreFile(value: String): AndroidDocument {
        val uri = bookmarkUri(value)
        DocumentGrants.requireRead(resolver, uri)
        val stream = resolver.openInputStream(uri) ?: throw FileNotFoundException("The Android document is unavailable")
        stream.close()
        return AndroidDocument(resolver, uri, false)
    }

    fun releaseFile(value: String) = DocumentGrants.releaseRead(resolver, bookmarkUri(value))

    private fun bookmarkUri(value: String): Uri {
        require(!value.contains('\u0000')) { "Invalid Android document bookmark" }
        return Uri.parse(value).also {
            require(it.scheme == ContentResolver.SCHEME_CONTENT && !it.authority.isNullOrEmpty()) {
                "Invalid Android document bookmark"
            }
        }
    }
}
