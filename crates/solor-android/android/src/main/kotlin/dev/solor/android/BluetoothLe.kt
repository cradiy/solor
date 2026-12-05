package dev.solor.android

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelUuid
import android.util.Log
import java.util.UUID

internal data class BleAdvertisementInfo(
    val address: String,
    val name: String?,
    val rssi: Int,
    val data: ByteArray,
)

internal data class BleCharacteristicInfo(val id: Int, val uuid: String, val properties: Int)
internal data class BleServiceInfo(val uuid: String, val characteristics: Array<BleCharacteristicInfo>)

@SuppressLint("MissingPermission") // Android checks permission on each Bluetooth operation.
internal class BluetoothLe(private val context: Context) : AutoCloseable {
    private val handler = Handler(Looper.getMainLooper())
    private val scans = mutableMapOf<Long, Scan>()
    private val connections = mutableMapOf<Long, Connection>()
    private var closed = false

    private fun adapter(): BluetoothAdapter {
        check(!closed)
        return context.getSystemService(BluetoothManager::class.java)?.adapter
            ?: throw UnsupportedOperationException("Bluetooth is unavailable")
    }

    @Suppress("DEPRECATION")
    fun scanPermissions(): Array<String> {
        if (Build.VERSION.SDK_INT < 31) return arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
        val info = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
        val index = info.requestedPermissions?.indexOf(Manifest.permission.BLUETOOTH_SCAN) ?: -1
        val flags = info.requestedPermissionsFlags?.getOrNull(index) ?: 0
        val nearby = arrayOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
        return if ((flags and android.content.pm.PackageInfo.REQUESTED_PERMISSION_NEVER_FOR_LOCATION) != 0) {
            nearby
        } else {
            nearby + arrayOf(Manifest.permission.ACCESS_COARSE_LOCATION, Manifest.permission.ACCESS_FINE_LOCATION)
        }
    }

    fun startScan(token: Long, milliseconds: Long, uuid: String?) {
        val scanner = checkNotNull(adapter().bluetoothLeScanner) { "Bluetooth scanning is unavailable while Bluetooth is off" }
        val scan = Scan(token, scanner)
        val filters = uuid?.let { listOf(ScanFilter.Builder().setServiceUuid(ParcelUuid.fromString(it)).build()) }
            ?: emptyList()
        scans[token] = scan
        try {
            scanner.startScan(filters, ScanSettings.Builder().build(), scan)
            handler.postDelayed(scan.finish, milliseconds)
        } catch (error: RuntimeException) {
            stopScan(token)
            throw error
        }
    }

    fun stopScan(token: Long) {
        scans.remove(token)?.close()
    }

    private inner class Scan(
        private val token: Long,
        private val scanner: android.bluetooth.le.BluetoothLeScanner,
    ) : ScanCallback(), AutoCloseable {
        private val found = linkedMapOf<String, BleAdvertisementInfo>()
        val finish = Runnable {
            if (scans.remove(token) === this) {
                close()
                Bridge.bleComplete(token, found.values.toTypedArray(), null)
            }
        }

        private fun record(result: ScanResult) {
            val address = result.device.address
            found[address] = BleAdvertisementInfo(
                address, result.scanRecord?.deviceName ?: found[address]?.name,
                result.rssi, result.scanRecord?.bytes?.copyOf() ?: byteArrayOf(),
            )
        }

        override fun onScanResult(callbackType: Int, result: ScanResult) {
            handler.post { if (scans[token] === this) record(result) }
        }

        override fun onBatchScanResults(results: List<ScanResult>) {
            handler.post { if (scans[token] === this) results.forEach(::record) }
        }

        override fun onScanFailed(errorCode: Int) {
            handler.post {
                if (scans.remove(token) === this) {
                    close()
                    Bridge.bleComplete(token, null, "BLE scan failed (Android status $errorCode)")
                }
            }
        }

        override fun close() {
            handler.removeCallbacks(finish)
            cleanup { scanner.stopScan(this) }
        }
    }

    fun connect(token: Long, address: String) {
        val device = adapter().getRemoteDevice(address)
        val connection = Connection(token)
        connections[token] = connection
        try {
            connection.gatt = checkNotNull(device.connectGatt(
                context, false, connection, BluetoothDevice.TRANSPORT_LE, BluetoothDevice.PHY_LE_1M_MASK, handler,
            ))
        } catch (error: RuntimeException) {
            connections.remove(token)
            throw error
        }
    }

    fun disconnect(token: Long) {
        connections[token]?.end("BLE connection closed")
    }

    fun read(connection: Long, token: Long, characteristic: Int) {
        val session = connection(connection)
        session.begin(token, characteristic, Operation.READ) { session.gatt.readCharacteristic(it) }
    }

    @Suppress("DEPRECATION")
    fun write(connection: Long, token: Long, characteristic: Int, data: ByteArray, withResponse: Boolean) {
        val session = connection(connection)
        val type = if (withResponse) BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
            else BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
        session.begin(token, characteristic, Operation.WRITE) {
            if (Build.VERSION.SDK_INT >= 33) {
                session.gatt.writeCharacteristic(it, data, type) == BluetoothStatusCodes.SUCCESS
            } else {
                it.writeType = type
                it.value = data
                session.gatt.writeCharacteristic(it)
            }
        }
    }

    fun setNotifications(connection: Long, token: Long, characteristic: Int, enabled: Boolean) {
        connection(connection).setNotifications(token, characteristic, enabled)
    }

    private fun connection(token: Long): Connection =
        checkNotNull(connections[token]) { "BLE connection is closed" }

    private enum class Operation { READ, WRITE, NOTIFY }

    private data class Pending(
        val token: Long,
        val characteristic: BluetoothGattCharacteristic,
        val operation: Operation,
        val enable: Boolean? = null,
    )

    private inner class Connection(private val id: Long) : BluetoothGattCallback() {
        lateinit var gatt: BluetoothGatt
        private var connected = false
        private var pending: Pending? = null
        private val characteristics = mutableMapOf<Int, BluetoothGattCharacteristic>()
        private val handles = java.util.IdentityHashMap<BluetoothGattCharacteristic, Int>()
        private val subscriptions = mutableSetOf<BluetoothGattCharacteristic>()

        private fun dispatch(source: BluetoothGatt, action: () -> Unit) {
            if (connections[id] === this && gatt === source) action()
        }

        override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
            dispatch(gatt) {
                if (status != BluetoothGatt.GATT_SUCCESS || newState == BluetoothProfile.STATE_DISCONNECTED) {
                    end("BLE disconnected (Android status $status)")
                } else if (newState == BluetoothProfile.STATE_CONNECTED && !connected) {
                    try {
                        if (!gatt.discoverServices()) end("Android could not start GATT discovery")
                    } catch (error: RuntimeException) {
                        end(error.message ?: "Android could not start GATT discovery")
                    }
                }
            }
        }

        override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
            dispatch(gatt) {
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    end("GATT discovery failed (Android status $status)")
                    return@dispatch
                }
                if (connected) return@dispatch
                val services = gatt.services.map { service ->
                    val items = service.characteristics.map { characteristic ->
                        val handle = characteristics.size
                        characteristics[handle] = characteristic
                        handles[characteristic] = handle
                        BleCharacteristicInfo(handle, characteristic.uuid.toString(), characteristic.properties)
                    }
                    BleServiceInfo(service.uuid.toString(), items.toTypedArray())
                }
                connected = true
                Bridge.bleComplete(id, services.toTypedArray(), null)
            }
        }

        // Rediscovery changes the instance identities. Close the session so old handles cannot be reused.
        override fun onServiceChanged(gatt: BluetoothGatt) {
            dispatch(gatt) { end("BLE service database changed") }
        }

        fun begin(
            token: Long,
            handle: Int,
            operation: Operation,
            start: (BluetoothGattCharacteristic) -> Boolean,
        ) {
            val characteristic = characteristic(handle)
            pending = Pending(token, characteristic, operation)
            try {
                check(start(characteristic)) { "Android rejected the GATT operation" }
            } catch (error: RuntimeException) {
                pending = null
                throw error
            }
        }

        private fun characteristic(handle: Int): BluetoothGattCharacteristic {
            check(connected && pending == null) { "The GATT connection is not ready or has a pending operation" }
            return requireNotNull(characteristics[handle]) { "Unknown GATT characteristic" }
        }

        @Suppress("DEPRECATION")
        fun setNotifications(token: Long, handle: Int, enable: Boolean) {
            val characteristic = characteristic(handle)
            if (enable == (characteristic in subscriptions)) {
                pending = Pending(token, characteristic, Operation.NOTIFY)
                dispatch(gatt) { complete(characteristic, Operation.NOTIFY, BluetoothGatt.GATT_SUCCESS) }
                return
            }
            val descriptor = requireNotNull(characteristic.getDescriptor(CLIENT_CONFIGURATION)) {
                "The characteristic has no client configuration descriptor"
            }
            val value = when {
                !enable -> BluetoothGattDescriptor.DISABLE_NOTIFICATION_VALUE
                characteristic.properties and BluetoothGattCharacteristic.PROPERTY_NOTIFY != 0 ->
                    BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                characteristic.properties and BluetoothGattCharacteristic.PROPERTY_INDICATE != 0 ->
                    BluetoothGattDescriptor.ENABLE_INDICATION_VALUE
                else -> throw IllegalArgumentException("The characteristic does not support notifications or indications")
            }
            pending = Pending(token, characteristic, Operation.NOTIFY, enable)
            try {
                check(gatt.setCharacteristicNotification(characteristic, enable)) {
                    "Android rejected the local GATT notification setting"
                }
                val accepted = if (Build.VERSION.SDK_INT >= 33) {
                    gatt.writeDescriptor(descriptor, value) == BluetoothStatusCodes.SUCCESS
                } else {
                    descriptor.value = value
                    gatt.writeDescriptor(descriptor)
                }
                check(accepted) { "Android rejected the GATT configuration write" }
            } catch (error: RuntimeException) {
                pending = null
                restoreNotification(characteristic)
                throw error
            }
        }

        private fun restoreNotification(characteristic: BluetoothGattCharacteristic) {
            cleanup { gatt.setCharacteristicNotification(characteristic, characteristic in subscriptions) }
        }

        private fun complete(
            characteristic: BluetoothGattCharacteristic,
            operation: Operation,
            status: Int,
            value: ByteArray? = null,
        ) {
            val request = pending ?: return
            if (request.characteristic !== characteristic || request.operation != operation) return
            pending = null
            if (request.enable != null) {
                if (status == BluetoothGatt.GATT_SUCCESS) {
                    if (request.enable) subscriptions.add(characteristic) else subscriptions.remove(characteristic)
                } else restoreNotification(characteristic)
            }
            val error = if (status == BluetoothGatt.GATT_SUCCESS) null else "GATT operation failed (Android status $status)"
            Bridge.bleComplete(request.token, value, error)
        }

        override fun onCharacteristicRead(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic,
                                          value: ByteArray, status: Int) {
            dispatch(gatt) { complete(characteristic, Operation.READ, status, value) }
        }

        @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
        override fun onCharacteristicRead(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, status: Int) {
            if (Build.VERSION.SDK_INT >= 33) return
            val value = characteristic.value?.copyOf()
            dispatch(gatt) { complete(characteristic, Operation.READ, status, value) }
        }

        override fun onCharacteristicWrite(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, status: Int) {
            dispatch(gatt) { complete(characteristic, Operation.WRITE, status) }
        }

        override fun onDescriptorWrite(gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, status: Int) {
            if (descriptor.uuid == CLIENT_CONFIGURATION) {
                dispatch(gatt) { complete(descriptor.characteristic, Operation.NOTIFY, status) }
            }
        }

        override fun onCharacteristicChanged(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, value: ByteArray) {
            dispatch(gatt) {
                val handle = handles[characteristic] ?: return@dispatch
                Bridge.bleNotification(id, handle, value)
            }
        }

        @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
        override fun onCharacteristicChanged(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic) {
            if (Build.VERSION.SDK_INT >= 33) return
            val value = characteristic.value?.copyOf() ?: return
            onCharacteristicChanged(gatt, characteristic, value)
        }

        fun end(reason: String) {
            if (connections.remove(id) !== this) return
            release()
            if (!connected) Bridge.bleComplete(id, null, reason)
            pending?.let { Bridge.bleComplete(it.token, null, reason) }
            pending = null
            Bridge.bleDisconnected(id)
        }

        fun release() {
            cleanup { gatt.disconnect() }
            cleanup { gatt.close() }
        }
    }

    override fun close() {
        closed = true
        val activeScans = scans.values.toList()
        val activeConnections = connections.values.toList()
        scans.clear()
        connections.clear()
        activeScans.forEach(Scan::close)
        activeConnections.forEach(Connection::release)
        handler.removeCallbacksAndMessages(null)
    }

    private inline fun cleanup(action: () -> Unit) {
        try {
            action()
        } catch (error: RuntimeException) {
            Log.w("Solor", "Unable to release Android Bluetooth resources", error)
        }
    }

    private companion object {
        val CLIENT_CONFIGURATION = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
    }
}
