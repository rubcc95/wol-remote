package dev.wolremote

import android.content.Intent
import android.net.VpnService
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import java.io.FileInputStream
import java.io.FileOutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Android VpnService connected to the standalone `boringtun` JNI library
 * (`libwol_vpn.so`, built from `crates/wol-vpn-jni`).
 */
class WolVpnService : VpnService() {

    private val running = AtomicBoolean(false)
    private var tun: ParcelFileDescriptor? = null
    private var workerThread: Thread? = null
    private var nativeHandle: Long = 0

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_START
        if (action == ACTION_STOP) {
            stopTunnel()
            return START_NOT_STICKY
        }

        val clientPriv = intent?.getStringExtra(EXTRA_CLIENT_PRIV) ?: return START_NOT_STICKY
        val serverPub = intent.getStringExtra(EXTRA_SERVER_PUB) ?: return START_NOT_STICKY
        val clientIp = intent.getStringExtra(EXTRA_CLIENT_IP) ?: return START_NOT_STICKY
        val endpointIp = intent.getStringExtra(EXTRA_ENDPOINT_IP) ?: return START_NOT_STICKY
        val endpointPort = intent.getIntExtra(EXTRA_ENDPOINT_PORT, 51820)

        startTunnel(clientPriv, serverPub, clientIp, endpointIp, endpointPort)
        return START_STICKY
    }

    private fun startTunnel(
        clientPriv: String,
        serverPub: String,
        clientIp: String,
        endpointIp: String,
        endpointPort: Int,
    ) {
        if (running.getAndSet(true)) return

        nativeHandle = nativeCreate(clientPriv, serverPub)
        if (nativeHandle == 0L) {
            running.set(false)
            stopSelf()
            return
        }

        tun = Builder()
            .setSession("WOL Remote")
            .addAddress(clientIp, 32)
            .addRoute("10.10.0.0", 24)
            .setMtu(1420)
            .establish()

        val pfd = tun ?: run {
            stopTunnel()
            return
        }

        notifyDocumentsRootsChanged()

        workerThread = Thread({
            val socket = DatagramSocket()
            protect(socket)
            val remote = InetSocketAddress(endpointIp, endpointPort)

            nativeInitiateHandshake(nativeHandle)?.let { hs ->
                socket.send(DatagramPacket(hs, hs.size, remote))
            }

            val tunIn = FileInputStream(pfd.fileDescriptor)
            val tunOut = FileOutputStream(pfd.fileDescriptor)
            val buf = ByteArray(2048)

            val timerThread = Thread({
                while (running.get()) {
                    try {
                        Thread.sleep(500)
                        if (!running.get() || nativeHandle == 0L) break
                        nativeUpdateTimers(nativeHandle)?.let { pkt ->
                            socket.send(DatagramPacket(pkt, pkt.size, remote))
                        }
                    } catch (_: InterruptedException) {
                        break
                    } catch (_: Exception) {
                        if (!running.get()) break
                    }
                }
            }, "wol-wg-timers")
            timerThread.start()

            val rxThread = Thread({
                val rxBuf = ByteArray(2048)
                while (running.get()) {
                    try {
                        val dp = DatagramPacket(rxBuf, rxBuf.size)
                        socket.receive(dp)
                        val pkt = dp.data.copyOf(dp.length)
                        val res = nativeDecapsulate(nativeHandle, pkt) ?: continue
                        if (res.isEmpty()) continue
                        val kind = res[0].toInt()
                        val payload = res.copyOfRange(1, res.size)
                        if (kind == 1) {
                            tunOut.write(payload)
                        } else if (kind == 2) {
                            socket.send(DatagramPacket(payload, payload.size, remote))
                        }
                    } catch (_: Exception) {
                        if (!running.get()) break
                    }
                }
            }, "wol-wg-rx")
            rxThread.start()

            while (running.get()) {
                try {
                    val n = tunIn.read(buf)
                    if (n > 0) {
                        val ip = buf.copyOf(n)
                        nativeEncapsulate(nativeHandle, ip)?.let { enc ->
                            socket.send(DatagramPacket(enc, enc.size, remote))
                        }
                    }
                } catch (_: Exception) {
                    if (!running.get()) break
                }
            }

            socket.close()
            rxThread.interrupt()
            timerThread.interrupt()
        }, "wol-wg-tx")
        workerThread?.start()
    }

    private fun stopTunnel() {
        running.set(false)
        try {
            tun?.close()
        } catch (_: Exception) {
        }
        tun = null
        workerThread?.interrupt()
        workerThread = null
        if (nativeHandle != 0L) {
            nativeDestroy(nativeHandle)
            nativeHandle = 0L
        }
        notifyDocumentsRootsChanged()
        stopSelf()
    }

    private fun notifyDocumentsRootsChanged() {
        try {
            contentResolver.notifyChange(
                DocumentsContract.buildRootsUri(WolDocumentsProvider.AUTHORITY),
                null,
            )
        } catch (_: Exception) {
        }
    }

    override fun onDestroy() {
        stopTunnel()
        super.onDestroy()
    }

    companion object {
        const val ACTION_START = "dev.wolremote.VPN_START"
        const val ACTION_STOP = "dev.wolremote.VPN_STOP"
        const val EXTRA_CLIENT_PRIV = "client_priv"
        const val EXTRA_SERVER_PUB = "server_pub"
        const val EXTRA_CLIENT_IP = "client_ip"
        const val EXTRA_ENDPOINT_IP = "endpoint_ip"
        const val EXTRA_ENDPOINT_PORT = "endpoint_port"

        init {
            System.loadLibrary("wol_vpn")
        }

        @JvmStatic external fun nativeCreate(clientPrivB64: String, serverPubB64: String): Long
        @JvmStatic external fun nativeInitiateHandshake(handle: Long): ByteArray?
        @JvmStatic external fun nativeEncapsulate(handle: Long, ipPacket: ByteArray): ByteArray?
        @JvmStatic external fun nativeDecapsulate(handle: Long, udpPacket: ByteArray): ByteArray?
        @JvmStatic external fun nativeUpdateTimers(handle: Long): ByteArray?
        @JvmStatic external fun nativeDestroy(handle: Long)
    }
}
