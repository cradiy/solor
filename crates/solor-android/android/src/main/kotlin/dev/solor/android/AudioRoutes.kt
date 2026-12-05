package dev.solor.android

import android.Manifest
import android.annotation.TargetApi
import android.content.Context
import android.content.pm.PackageManager
import android.media.MediaRoute2Info
import android.media.MediaRouter2
import android.media.RouteDiscoveryPreference
import android.os.Build

internal data class AudioOutputInfo(val id: String, val name: String, val kind: Int, val selected: Boolean)
internal data class AudioOutputSnapshot(
    val outputs: Array<AudioOutputInfo>,
    val bluetoothPermissionRequired: Boolean,
    val failedOutput: String?,
)

@TargetApi(30)
internal class AudioRoutes(private val context: Context) : AutoCloseable {
    private val router = MediaRouter2.getInstance(context)
    private var closed = false
    private var requestedOutput: String? = null
    private var failedOutput: String? = null

    private val routes = object : MediaRouter2.RouteCallback() {
        override fun onRoutesAdded(routes: List<MediaRoute2Info>) = changed()
        override fun onRoutesRemoved(routes: List<MediaRoute2Info>) = changed()
        override fun onRoutesChanged(routes: List<MediaRoute2Info>) = changed()
        override fun onRoutesUpdated(routes: List<MediaRoute2Info>) = changed()
    }
    private val controller = object : MediaRouter2.ControllerCallback() {
        override fun onControllerUpdated(controller: MediaRouter2.RoutingController) = selectionChanged(controller)
    }
    private val transfers = object : MediaRouter2.TransferCallback() {
        override fun onTransfer(oldController: MediaRouter2.RoutingController, newController: MediaRouter2.RoutingController) =
            selectionChanged(newController)

        override fun onTransferFailure(requestedRoute: MediaRoute2Info) {
            if (closed || requestedOutput != requestedRoute.id) return
            requestedOutput = null
            failedOutput = requestedRoute.id
            changed()
        }
    }

    init {
        val executor = context.mainExecutor
        try {
            router.registerRouteCallback(executor, routes,
                RouteDiscoveryPreference.Builder(listOf(MediaRoute2Info.FEATURE_LIVE_AUDIO), false).build())
            router.registerControllerCallback(executor, controller)
            router.registerTransferCallback(executor, transfers)
        } catch (error: RuntimeException) {
            close()
            throw error
        }
    }

    private fun changed() {
        if (!closed) Bridge.audioOutputsChanged()
    }

    private fun selectionChanged(controller: MediaRouter2.RoutingController) {
        val selected = controller.selectedRoutes
        if (selected.any { it.id == requestedOutput }) requestedOutput = null
        if (selected.any { it.id == failedOutput }) failedOutput = null
        changed()
    }

    private fun available(selected: List<MediaRoute2Info>) =
        (selected + router.routes.filter { it.isSystemRoute }).distinctBy { it.id }

    fun snapshot(): AudioOutputSnapshot {
        val selected = router.systemController.selectedRoutes
        val selectedIds = selected.mapTo(mutableSetOf()) { it.id }
        val outputs = available(selected).map { route ->
            AudioOutputInfo(route.id, route.name.toString(), route.type, route.id in selectedIds)
        }
        val authorizationRequired = Build.VERSION.SDK_INT >= 31 && (
            context.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) != PackageManager.PERMISSION_GRANTED ||
            context.checkSelfPermission(Manifest.permission.BLUETOOTH_SCAN) != PackageManager.PERMISSION_GRANTED
        )
        return AudioOutputSnapshot(outputs.toTypedArray(), authorizationRequired,
            failedOutput?.takeUnless { it in selectedIds })
    }

    fun select(id: String) {
        val selected = router.systemController.selectedRoutes
        val route = requireNotNull(available(selected).firstOrNull { it.id == id }) {
            "Audio output is no longer available"
        }
        val previousFailure = failedOutput
        val previousRequest = requestedOutput
        requestedOutput = id.takeUnless { selected.any { route -> route.id == id } }
        failedOutput = null
        try {
            if (requestedOutput != null) router.transferTo(route)
            if (previousFailure != null) context.mainExecutor.execute(::changed)
        } catch (error: RuntimeException) {
            failedOutput = previousFailure
            requestedOutput = previousRequest
            throw error
        }
    }

    override fun close() {
        closed = true
        router.unregisterTransferCallback(transfers)
        router.unregisterControllerCallback(controller)
        router.unregisterRouteCallback(routes)
    }
}
