package dev.wolremote

import com.jcraft.jsch.ChannelExec
import com.jcraft.jsch.JSch
import com.jcraft.jsch.KeyPair
import java.io.ByteArrayOutputStream

/**
 * Cliente SSH directo basado en com.github.mwiede:jsch (soporta claves Ed25519 y ECDSA).
 */
object SshClient {

    data class CommandResult(
        val stdout: String,
        val stderr: String,
        val exitStatus: Int,
    )

    data class KeypairResult(
        val privateKeyOpenSsh: String,
        val publicKeyOpenSsh: String,
        val algorithm: String,
    )

    /**
     * Genera un par de claves SSH. Intenta Ed25519 primero; si el JCA del dispositivo
     * (Android < 13) no lo soporta, usa ECDSA P-256 como respaldo compatible con API 26+.
     */
    fun generateKeypair(comment: String = "wol-remote-android"): KeypairResult {
        val jsch = JSch()
        var algorithm = "Ed25519"
        val keyPair: KeyPair = try {
            KeyPair.genKeyPair(jsch, KeyPair.ED25519)
        } catch (_: Exception) {
            algorithm = "ECDSA-256"
            KeyPair.genKeyPair(jsch, KeyPair.ECDSA, 256)
        }

        try {
            val privOut = ByteArrayOutputStream()
            val pubOut = ByteArrayOutputStream()
            keyPair.writePrivateKey(privOut)
            keyPair.writePublicKey(pubOut, comment)
            return KeypairResult(
                privateKeyOpenSsh = privOut.toString(Charsets.UTF_8.name()),
                publicKeyOpenSsh = pubOut.toString(Charsets.UTF_8.name()).trim(),
                algorithm = algorithm,
            )
        } finally {
            keyPair.dispose()
        }
    }

    /**
     * Ejecuta un comando remoto por SSH usando autenticación por clave pública.
     * Debe llamarse siempre desde un hilo secundario.
     */
    fun execCommand(
        host: String,
        port: Int,
        user: String,
        privateKeyOpenSsh: String,
        publicKeyOpenSsh: String?,
        command: String,
        timeoutMs: Int = 15_000,
    ): CommandResult {
        val jsch = JSch()
        val privBytes = privateKeyOpenSsh.toByteArray(Charsets.UTF_8)
        val pubBytes = publicKeyOpenSsh?.takeIf { it.isNotBlank() }?.toByteArray(Charsets.UTF_8)
        jsch.addIdentity("wol-remote", privBytes, pubBytes, null)

        val session = jsch.getSession(user.trim(), host.trim(), port)
        session.setConfig("StrictHostKeyChecking", "no")
        session.setConfig("PreferredAuthentications", "publickey")
        session.timeout = timeoutMs
        session.connect(timeoutMs)

        var channel: ChannelExec? = null
        try {
            channel = session.openChannel("exec") as ChannelExec
            channel.setCommand(command)
            val stdoutBuf = ByteArrayOutputStream()
            val stderrBuf = ByteArrayOutputStream()
            val stdoutStream = channel.inputStream
            val stderrStream = channel.errStream
            channel.connect(timeoutMs)

            val deadline = System.currentTimeMillis() + timeoutMs
            val tmp = ByteArray(4096)

            while (true) {
                while (stdoutStream.available() > 0) {
                    val n = stdoutStream.read(tmp, 0, tmp.size)
                    if (n < 0) break
                    stdoutBuf.write(tmp, 0, n)
                }
                while (stderrStream.available() > 0) {
                    val n = stderrStream.read(tmp, 0, tmp.size)
                    if (n < 0) break
                    stderrBuf.write(tmp, 0, n)
                }

                if (channel.isClosed) {
                    if (stdoutStream.available() > 0 || stderrStream.available() > 0) continue
                    break
                }
                if (System.currentTimeMillis() > deadline) {
                    throw RuntimeException("Tiempo de espera agotado al ejecutar el comando SSH")
                }
                Thread.sleep(50)
            }

            return CommandResult(
                stdout = stdoutBuf.toString(Charsets.UTF_8.name()),
                stderr = stderrBuf.toString(Charsets.UTF_8.name()),
                exitStatus = channel.exitStatus,
            )
        } finally {
            try {
                channel?.disconnect()
            } catch (_: Exception) {
            }
            try {
                session.disconnect()
            } catch (_: Exception) {
            }
        }
    }
}
