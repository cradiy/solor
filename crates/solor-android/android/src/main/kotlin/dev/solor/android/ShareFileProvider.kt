package dev.solor.android

import android.content.ComponentName
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.content.pm.ProviderInfo
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileNotFoundException
import java.util.Locale

private const val FALLBACK_MIME = "application/octet-stream"

internal fun mimeForName(name: String): String =
    MimeTypeMap.getSingleton()
        .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase(Locale.ROOT))
        ?: FALLBACK_MIME

/** Provides read-only, exact URI grants for cache and Solor AppData files. */
class ShareFileProvider : ContentProvider() {
    private lateinit var authority: String

    override fun attachInfo(context: Context, info: ProviderInfo) {
        require(!info.exported && info.grantUriPermissions)
        authority = info.authority
        require(authority.isNotBlank() && ';' !in authority)
        super.attachInfo(context, info)
    }

    override fun onCreate() = true

    override fun getType(uri: Uri): String = mimeForName(uri.lastPathSegment.orEmpty())

    override fun query(
        uri: Uri, projection: Array<out String>?, selection: String?,
        selectionArgs: Array<out String>?, sortOrder: String?,
    ): Cursor {
        val file = resolve(uri)
        val columns = (projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE))
            .filter { it == OpenableColumns.DISPLAY_NAME || it == OpenableColumns.SIZE }
        return MatrixCursor(columns.toTypedArray(), 1).apply {
            val row = newRow()
            for (column in columns) {
                row.add(if (column == OpenableColumns.DISPLAY_NAME) file.name else file.length())
            }
        }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("Shared files are read-only")
        return ParcelFileDescriptor.open(resolve(uri), ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? =
        throw UnsupportedOperationException("Shared files are read-only")

    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int =
        throw UnsupportedOperationException("Shared files are read-only")

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int =
        throw UnsupportedOperationException("Shared files are read-only")

    private fun resolve(uri: Uri): File {
        val context = checkNotNull(context)
        val parts = uri.pathSegments
        if (uri.scheme != "content" || uri.authority != authority || parts.size != 2) {
            throw FileNotFoundException("Invalid Solor file URI")
        }
        val root = when (parts[0]) {
            "cache" -> context.cacheDir
            "data" -> context.filesDir
            else -> throw FileNotFoundException("Unknown Solor file URI root")
        }
        val file = File(root, parts[1]).canonicalFile
        if (fileUri(context, file, authority) != uri) throw SecurityException("Invalid Solor file URI path")
        return file
    }

    internal companion object {
        fun fileUri(context: Context, file: File): Uri {
            val provider = try {
                context.packageManager.getProviderInfo(ComponentName(context, ShareFileProvider::class.java), 0)
            } catch (error: PackageManager.NameNotFoundException) {
                throw UnsupportedOperationException("The Android share provider is unavailable", error)
            }
            return fileUri(context, file, provider.authority)
        }

        private fun fileUri(context: Context, file: File, authority: String): Uri {
            val path = file.canonicalFile.toPath()
            val cache = context.cacheDir.canonicalFile.toPath()
            val files = context.filesDir.canonicalFile.toPath()
            val (kind, relative) = if (path.startsWith(cache) && path != cache) {
                "cache" to cache.relativize(path)
            } else if (path.startsWith(files)) {
                val relative = files.relativize(path)
                // SystemLocation::AppData resolves to filesDir/<app id>/data.
                if (relative.nameCount < 3 || relative.getName(1).toString() != "data") {
                    throw SecurityException("Only app data and cache files can be shared")
                }
                "data" to relative
            } else {
                throw SecurityException("Only app data and cache files can be shared")
            }
            if (!path.toFile().isFile) throw FileNotFoundException("The shared file is unavailable")
            return Uri.Builder().scheme("content").authority(authority)
                .appendPath(kind).appendPath(relative.toString()).build()
        }
    }
}
