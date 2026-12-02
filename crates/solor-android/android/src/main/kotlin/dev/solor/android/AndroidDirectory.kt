package dev.solor.android

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.FileNotFoundException
import java.io.IOException

internal class AndroidDirectory(
    private val resolver: ContentResolver,
    private val tree: Uri,
    private val offeredPersistentModes: Int,
) {
    init {
        require(tree.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(tree)) {
            "Android directory selection requires a document tree URI"
        }
    }

    private val root = DocumentsContract.getTreeDocumentId(tree)

    fun validate() {
        val document = DocumentsContract.buildDocumentUriUsingTree(tree, root)
        if (resolver.getType(document) != Document.MIME_TYPE_DIR) {
            throw FileNotFoundException("The selected Android directory is unavailable")
        }
    }

    fun persist(): String {
        DocumentGrants.persist(resolver, tree, writable = false, offered = offeredPersistentModes)
        return tree.toString()
    }

    fun readDir(relativePath: String): Array<AndroidDirectoryEntry> {
        val directory = resolveDirectory(relativePath)
        return children(directory).use { rows ->
            val name = rows.getColumnIndexOrThrow(Document.COLUMN_DISPLAY_NAME)
            val mime = rows.getColumnIndexOrThrow(Document.COLUMN_MIME_TYPE)
            buildList {
                while (rows.moveToNext()) {
                    add(AndroidDirectoryEntry(rows.getString(name), rows.getString(mime) == Document.MIME_TYPE_DIR))
                }
            }.toTypedArray()
        }
    }

    fun openFile(relativePath: String): AndroidDocument {
        val directory = resolveDirectory(relativePath.substringBeforeLast('/', ""))
        val child = findChild(directory, relativePath.substringAfterLast('/'))
        require(!child.directory) { "The selected Android document is a directory" }
        val uri = DocumentsContract.buildDocumentUriUsingTree(tree, child.id)
        return AndroidDocument(resolver, uri, 0, false)
    }

    private fun resolveDirectory(relativePath: String): String {
        if (relativePath.isEmpty()) return root
        var directory = root
        for (name in relativePath.split('/')) {
            val child = findChild(directory, name)
            require(child.directory) { "The Android path component is not a directory: $name" }
            directory = child.id
        }
        return directory
    }

    private fun findChild(parent: String, name: String): Child {
        return children(parent).use { rows ->
            val id = rows.getColumnIndexOrThrow(Document.COLUMN_DOCUMENT_ID)
            val displayName = rows.getColumnIndexOrThrow(Document.COLUMN_DISPLAY_NAME)
            val mime = rows.getColumnIndexOrThrow(Document.COLUMN_MIME_TYPE)
            var found: Child? = null
            while (rows.moveToNext()) {
                if (name != rows.getString(displayName)) continue
                if (found != null) throw IOException("Ambiguous Android document name: $name")
                found = Child(rows.getString(id), rows.getString(mime) == Document.MIME_TYPE_DIR)
            }
            found ?: throw FileNotFoundException("Android document not found: $name")
        }
    }

    private fun children(parent: String) = resolver.query(
        DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent),
        CHILD_COLUMNS, null, null, null,
    ) ?: throw IOException("Android document provider returned no directory listing")

    private data class Child(val id: String, val directory: Boolean)

    private companion object {
        val CHILD_COLUMNS = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
    }
}

internal data class AndroidDirectoryEntry(val name: String, val directory: Boolean)
