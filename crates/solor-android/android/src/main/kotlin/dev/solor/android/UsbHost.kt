package dev.solor.android

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbManager
import android.os.Build
import java.util.UUID

internal data class UsbAttachment(val id: Long, val device: UsbDevice)
internal data class OpenUsbDevice(val device: UsbDevice, val connection: UsbDeviceConnection)

internal class UsbHost(private val context: Context) : AutoCloseable {
    private val manager = context.getSystemService(UsbManager::class.java)
        ?.takeIf { context.packageManager.hasSystemFeature(PackageManager.FEATURE_USB_HOST) }
        ?: throw UnsupportedOperationException("Android USB host mode is unavailable")
    private val attached = mutableMapOf<String, UsbAttachment>()
    private val pending = mutableMapOf<Int, PermissionRequest>()
    private val permissionAction = context.packageName + ".solor.usb." + UUID.randomUUID()
    private var lastAttachment = 0L

    private data class PermissionRequest(val attachment: UsbAttachment, val intent: PendingIntent)

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                permissionAction -> completePermission(intent.getIntExtra("token", 0))
                UsbManager.ACTION_USB_DEVICE_ATTACHED, UsbManager.ACTION_USB_DEVICE_DETACHED -> {
                    if (intent.action == UsbManager.ACTION_USB_DEVICE_DETACHED) {
                        detachedDevice(intent)?.let { detach(it.deviceName) }
                    }
                    refresh()
                    Bridge.usbDevicesChanged()
                }
            }
        }
    }

    init {
        val filter = IntentFilter(permissionAction).apply {
            addAction(UsbManager.ACTION_USB_DEVICE_ATTACHED)
            addAction(UsbManager.ACTION_USB_DEVICE_DETACHED)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("DEPRECATION")
            context.registerReceiver(receiver, filter)
        }
    }

    @Suppress("DEPRECATION")
    private fun detachedDevice(intent: Intent): UsbDevice? =
        intent.getParcelableExtra<UsbDevice>(UsbManager.EXTRA_DEVICE)

    private fun refresh() {
        val current = manager.deviceList
        attached.keys.filterNot(current::containsKey).forEach(::detach)
        for ((name, device) in current) {
            attached.getOrPut(name) {
                lastAttachment = Math.incrementExact(lastAttachment)
                UsbAttachment(lastAttachment, device)
            }
        }
    }

    private fun detach(name: String) {
        val attachment = attached.remove(name) ?: return
        val tokens = pending.filterValues { it.attachment.id == attachment.id }.keys
        for (token in tokens) {
            pending.remove(token)?.intent?.cancel()
            Bridge.usbPermissionResult(token, false, "USB device was disconnected")
        }
        Bridge.usbDetached(attachment.id)
    }

    fun devices(): Array<UsbAttachment> {
        refresh()
        return attached.toSortedMap().values.toTypedArray()
    }

    private fun current(id: Long): UsbAttachment {
        refresh()
        return attached.values.firstOrNull { it.id == id }
            ?: throw java.io.FileNotFoundException("USB device was disconnected")
    }

    fun hasPermission(id: Long): Boolean = manager.hasPermission(current(id).device)

    fun requestPermission(id: Long, token: Int) {
        val attachment = current(id)
        val device = attachment.device
        if (manager.hasPermission(device)) {
            Bridge.usbPermissionResult(token, true, null)
            return
        }
        check(pending.values.none { it.attachment.id == id }) { "A USB permission request is already active for this device" }
        val intent = Intent(permissionAction).setPackage(context.packageName).putExtra("token", token)
        val callback = PendingIntent.getBroadcast(
            context, token, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT,
        )
        pending[token] = PermissionRequest(attachment, callback)
        try {
            manager.requestPermission(device, callback)
        } catch (error: RuntimeException) {
            cancelPermission(token)
            throw error
        }
    }

    fun cancelPermission(token: Int) {
        pending.remove(token)?.intent?.cancel()
    }

    private fun completePermission(token: Int) {
        refresh()
        val request = pending.remove(token) ?: return
        try {
            // The immutable intent identifies the request. The manager owns the actual grant.
            val granted = manager.hasPermission(request.attachment.device)
            Bridge.usbPermissionResult(token, granted, null)
        } catch (error: RuntimeException) {
            Bridge.usbPermissionResult(token, false, error.message ?: "Unable to check USB permission")
        }
    }

    fun open(id: Long): OpenUsbDevice {
        val device = current(id).device
        if (!manager.hasPermission(device)) throw SecurityException("USB permission is required")
        val connection = manager.openDevice(device) ?: throw java.io.IOException("Unable to open the USB device")
        return OpenUsbDevice(device, connection)
    }

    override fun close() {
        context.unregisterReceiver(receiver)
        pending.values.forEach { it.intent.cancel() }
        pending.clear()
        attached.clear()
    }
}
