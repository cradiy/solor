package dev.solor.android

import android.app.Activity
import android.content.ContentResolver
import android.net.Uri
import android.util.Log
import android.view.DragEvent

internal fun receiveFileDrop(activity: Activity, event: DragEvent): Boolean {
    val clip = event.clipData ?: return false
    val uris = linkedSetOf<Uri>()
    for (index in 0 until clip.itemCount) {
        val uri = clip.getItemAt(index).uri ?: continue
        if (uri.scheme == ContentResolver.SCHEME_CONTENT && !uri.authority.isNullOrEmpty()) {
            uris.add(uri)
        }
    }
    if (uris.isEmpty()) return false

    try {
        // The Activity owns this grant. Releasing it early can invalidate another
        // handle to the same URI, including one returned by the file picker.
        activity.requestDragAndDropPermissions(event)
    } catch (_: SecurityException) {
        Log.w("Solor", "Android could not grant access to the dropped files")
        return false
    }
    val resolver = activity.applicationContext.contentResolver
    // Android checks whether the source actually offered persistent access.
    val documents = uris.map {
        AndroidDocument(resolver, it, DocumentGrants.modes(false), grantedWrite = false)
    }.toTypedArray()
    return Bridge.dropFiles(documents)
}
