package dev.solor.android

import android.app.Activity
import android.content.pm.PackageManager
import android.content.pm.PermissionInfo

internal class RuntimePermissions(private val activity: Activity) {
    private data class Request(val code: Int, val names: Array<String>)
    private var pending: Request? = null

    fun status(name: String): Int = if (name in declared()) statusOf(name) else UNDECLARED

    @Suppress("DEPRECATION")
    private fun declared() = activity.packageManager
        .getPackageInfo(activity.packageName, PackageManager.GET_PERMISSIONS)
        .requestedPermissions.orEmpty()

    private fun statusOf(name: String): Int = when {
        activity.checkSelfPermission(name) == PackageManager.PERMISSION_GRANTED -> GRANTED
        activity.shouldShowRequestPermissionRationale(name) -> DENIED_WITH_RATIONALE
        else -> DENIED
    }

    @Suppress("DEPRECATION")
    fun request(code: Int, names: Array<String>) {
        try {
            check(pending == null) { "Another Android permission request is pending" }
            val declared = declared()
            val statuses = IntArray(names.size) { index ->
                val name = names[index]
                require(name in declared) { "Android permission $name is not declared in the installed manifest" }
                val status = statusOf(name)
                if (status != GRANTED) {
                    val info = try {
                        activity.packageManager.getPermissionInfo(name, 0)
                    } catch (_: PackageManager.NameNotFoundException) {
                        throw IllegalArgumentException("Android permission $name is unavailable on this device")
                    }
                    require(info.protectionLevel and PermissionInfo.PROTECTION_MASK_BASE ==
                        PermissionInfo.PROTECTION_DANGEROUS) {
                        "Android permission $name is not a runtime permission"
                    }
                }
                status
            }
            if (statuses.all { it == GRANTED }) {
                Bridge.permissionResult(code, statuses, null)
                return
            }
            pending = Request(code, names)
            // Keep already granted members in the same request. Android can
            // require related permissions, such as fine and coarse location, together.
            activity.requestPermissions(names, code)
        } catch (error: RuntimeException) {
            if (pending?.code == code) pending = null
            Bridge.permissionResult(code, null, error.message ?: "Android permission request failed")
        }
    }

    fun complete(code: Int, names: Array<out String>, grants: IntArray): Boolean {
        val request = pending ?: return false
        if (request.code != code) return false
        pending = null
        val statuses = try {
            if (names.isEmpty() && grants.isEmpty()) null
            else {
                check(names.size == grants.size && names.size == request.names.size &&
                    names.toSet() == request.names.toSet()) { "Android returned unexpected permissions" }
                IntArray(request.names.size) { statusOf(request.names[it]) }
            }
        } catch (error: RuntimeException) {
            Bridge.permissionResult(code, null, error.message ?: "Could not read Android permission results")
            return true
        }
        Bridge.permissionResult(code, statuses, null)
        return true
    }

    fun close() { pending = null }

    private companion object {
        const val UNDECLARED = -1
        const val GRANTED = 0
        const val DENIED = 1
        const val DENIED_WITH_RATIONALE = 2
    }
}
