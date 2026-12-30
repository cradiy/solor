package dev.solor.android

import android.app.Activity
import android.content.ComponentName
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Build

internal class AppIconHost(private val activity: Activity) {
    private data class Alias(
        val component: ComponentName,
        val name: String?,
        val defaultEnabled: Boolean,
    )

    private var hasPending = false
    private var pendingName: String? = null

    private fun aliases(): List<Alias> {
        val pm = activity.packageManager
        val flags = PackageManager.GET_ACTIVITIES or
            PackageManager.GET_META_DATA or
            PackageManager.MATCH_DISABLED_COMPONENTS
        val info = if (Build.VERSION.SDK_INT >= 33) {
            pm.getPackageInfo(
                activity.packageName,
                PackageManager.PackageInfoFlags.of(flags.toLong()),
            )
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageInfo(activity.packageName, flags)
        }
        val activities: Array<ActivityInfo> = info.activities ?: return emptyList()
        return activities.mapNotNull { entry ->
            if (entry.targetActivity == null) return@mapNotNull null
            val raw = entry.metaData?.getString(META_KEY) ?: return@mapNotNull null
            val name = when {
                raw == DEFAULT_VALUE -> null
                raw.startsWith(ICON_PREFIX) -> raw.removePrefix(ICON_PREFIX).takeIf { it.isNotEmpty() }
                raw.isNotEmpty() -> raw
                else -> null
            }
            Alias(ComponentName(activity.packageName, entry.name), name, entry.enabled)
        }
    }

    private fun isEnabled(alias: Alias): Boolean =
        when (activity.packageManager.getComponentEnabledSetting(alias.component)) {
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED -> true
            PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.COMPONENT_ENABLED_STATE_DISABLED_USER,
            PackageManager.COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED -> false
            else -> alias.defaultEnabled
        }

    fun availableIcons(): Array<String> =
        aliases().mapNotNull { it.name }.distinct().sorted().toTypedArray()

    fun currentIcon(): String? {
        if (hasPending) return pendingName
        val entries = aliases()
        if (entries.isEmpty()) return null
        return entries.firstOrNull(::isEnabled)?.name
    }

    fun setIcon(name: String?, immediate: Boolean): Int {
        val entries = aliases()
        if (entries.isEmpty()) return STATUS_UNSUPPORTED
        val target = entries.firstOrNull { it.name == name } ?: return STATUS_NOT_FOUND
        if (!immediate) {
            val active = entries.firstOrNull(::isEnabled)
            if (active != null && active.component == target.component &&
                entries.all { it.component == target.component || !isEnabled(it) }
            ) {
                hasPending = false
                pendingName = null
            } else {
                hasPending = true
                pendingName = name
            }
            return STATUS_OK
        }
        hasPending = false
        pendingName = null
        applyAliases(entries, target)
        return STATUS_OK
    }

    fun applyPending() {
        if (!hasPending) return
        val targetName = pendingName
        hasPending = false
        pendingName = null
        val entries = aliases()
        val target = entries.firstOrNull { it.name == targetName } ?: return
        applyAliases(entries, target)
    }

    private fun applyAliases(entries: List<Alias>, target: Alias) {
        val pm = activity.packageManager
        if (!isEnabled(target)) {
            pm.setComponentEnabledSetting(
                target.component,
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
                PackageManager.DONT_KILL_APP,
            )
        }
        for (entry in entries) {
            if (entry.component != target.component && isEnabled(entry)) {
                pm.setComponentEnabledSetting(
                    entry.component,
                    PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    PackageManager.DONT_KILL_APP,
                )
            }
        }
    }

    companion object {
        private const val META_KEY = "dev.solor.android.APP_ICON"
        private const val DEFAULT_VALUE = "default"
        private const val ICON_PREFIX = "icon:"
        private const val STATUS_OK = 0
        private const val STATUS_UNSUPPORTED = 1
        private const val STATUS_NOT_FOUND = 2
    }
}
