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
    private val writable: Boolean,
) {
    init {
        require(tree.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(tree)) {
            "Android directory selection requires a document tree URI"
        }
    }

    private val root = DocumentsContract.getTreeDocumentId(tree)

    fun validate(requireWrite: Boolean) {
        if (requireWrite) requireWriteAccess()
        if (resolver.getType(documentUri(root)) != Document.MIME_TYPE_DIR) {
            throw FileNotFoundException("The selected Android directory is unavailable")
        }
    }

    fun persist(): String {
        DocumentGrants.persist(resolver, tree, writable, offeredPersistentModes)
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
        val child = requireChild(directory, relativePath.substringAfterLast('/'))
        require(!child.directory) { "The selected Android document is a directory" }
        return AndroidDocument(resolver, documentUri(child.id), 0, writable)
    }

    fun createDirectory(relativePath: String) {
        requireWriteAccess()
        synchronized(mutations) { ensureDirectories(relativePath) }
    }

    fun createFile(relativePath: String, mimeType: String): AndroidDocument? {
        requireWriteAccess()
        require(mimeType != Document.MIME_TYPE_DIR) { "A file cannot use the directory MIME type" }
        return synchronized(mutations) {
            val directory = ensureDirectories(relativePath.substringBeforeLast('/', ""))
            val name = relativePath.substringAfterLast('/')
            if (findChild(directory, name) != null) return@synchronized null
            val uri = createDocument(directory, name, mimeType)
            AndroidDocument(resolver, uri, 0, true)
        }
    }

    private fun requireWriteAccess() {
        if (!writable) throw SecurityException("The Android directory has no read/write grant")
    }

    private fun ensureDirectories(relativePath: String): String {
        if (relativePath.isEmpty()) return root
        var directory = root
        for (name in relativePath.split('/')) {
            var child = findChild(directory, name)
            if (child == null) {
                val created = createDocument(directory, name, Document.MIME_TYPE_DIR)
                child = requireChild(directory, name)
                if (child.id != DocumentsContract.getDocumentId(created)) {
                    throw IOException("The Android provider did not create the requested directory: $name")
                }
            }
            require(child.directory) { "The Android path component is not a directory: $name" }
            directory = child.id
        }
        return directory
    }

    private fun createDocument(parent: String, name: String, mimeType: String): Uri {
        val uri = DocumentsContract.createDocument(resolver, documentUri(parent), mimeType, name)
            ?: throw IOException("The Android provider could not create: $name")
        return documentUri(DocumentsContract.getDocumentId(uri))
    }

    private fun documentUri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    private fun resolveDirectory(relativePath: String): String {
        if (relativePath.isEmpty()) return root
        var directory = root
        for (name in relativePath.split('/')) {
            val child = requireChild(directory, name)
            require(child.directory) { "The Android path component is not a directory: $name" }
            directory = child.id
        }
        return directory
    }

    private fun requireChild(parent: String, name: String): Child =
        findChild(parent, name) ?: throw FileNotFoundException("Android document not found: $name")

    private fun findChild(parent: String, name: String): Child? {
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
            found
        }
    }

    private fun children(parent: String) = resolver.query(
        DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent),
        CHILD_COLUMNS, null, null, null,
    ) ?: throw IOException("Android document provider returned no directory listing")

    private data class Child(val id: String, val directory: Boolean)

    private companion object {
        // Overlapping tree grants can address the same parent document.
        val mutations = Any()
        val CHILD_COLUMNS = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
    }
}

internal data class AndroidDirectoryEntry(val name: String, val directory: Boolean)
