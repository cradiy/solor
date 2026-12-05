package dev.solor.android

import android.annotation.TargetApi
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import java.util.concurrent.Executor

internal class ResourceMonitor(private val application: Context) : ComponentCallbacks2, AutoCloseable {
    private val handler = Handler(Looper.getMainLooper())
    private var started = false
    private var thermal: ThermalMonitor? = null
    val thermalStatus: Int get() = thermal?.status ?: -1

    fun start() {
        if (started) return
        application.registerComponentCallbacks(this)
        started = true
        if (Build.VERSION.SDK_INT >= 29) {
            try {
                thermal = ThermalMonitor(application, handler) { status ->
                    if (started) Bridge.thermalStatusChanged(status)
                }
            } catch (error: RuntimeException) {
                Log.w("Solor", "Thermal status monitoring is unavailable", error)
            }
        }
    }

    override fun onTrimMemory(level: Int) {
        handler.post {
            if (started) Bridge.trimMemory(level)
        }
    }

    override fun onConfigurationChanged(configuration: Configuration) = Unit

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onLowMemory() = Unit

    override fun close() {
        if (!started) return
        started = false
        application.unregisterComponentCallbacks(this)
        try {
            thermal?.close()
        } catch (error: RuntimeException) {
            Log.w("Solor", "Unable to unregister the thermal status listener", error)
        } finally {
            thermal = null
            handler.removeCallbacksAndMessages(null)
        }
    }
}

@TargetApi(29)
private class ThermalMonitor(application: Context, handler: Handler, changed: (Int) -> Unit) : AutoCloseable {
    private val manager = checkNotNull(application.getSystemService(PowerManager::class.java))
    var status = manager.currentThermalStatus
        private set

    private val listener = PowerManager.OnThermalStatusChangedListener { next ->
        status = next
        changed(next)
    }

    init {
        manager.addThermalStatusListener(Executor { handler.post(it) }, listener)
    }

    override fun close() {
        manager.removeThermalStatusListener(listener)
    }
}
