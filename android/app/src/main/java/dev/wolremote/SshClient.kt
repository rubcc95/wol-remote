package dev.wolremote

import com.jcraft.jsch.ChannelExec
import com.jcraft.jsch.ChannelShell
import com.jcraft.jsch.JSch
import com.jcraft.jsch.KeyPair
import com.jcraft.jsch.Session
import java.io.ByteArrayOutputStream
import java.io.OutputStream
import java.util.concurrent.atomic.AtomicBoolean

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

    /**
     * Persistent interactive SSH shell with PTY (supports `sudo` password prompts,
     * persistent `cd`, and live streaming output).
     */
    class InteractiveShell(
        private val host: String,
        private val port: Int,
        private val user: String,
        private val privateKeyOpenSsh: String,
        private val publicKeyOpenSsh: String?,
        private val onOutput: (String) -> Unit,
        private val onClosed: () -> Unit,
    ) {
        private var session: Session? = null
        private var channel: ChannelShell? = null
        private var stdin: OutputStream? = null
        private var readerThread: Thread? = null
        private val closed = AtomicBoolean(false)

        fun isConnected(): Boolean =
            !closed.get() && (channel?.isConnected == true) && (session?.isConnected == true)

        fun connect(timeoutMs: Int = 10_000) {
            val jsch = JSch()
            val privBytes = privateKeyOpenSsh.toByteArray(Charsets.UTF_8)
            val pubBytes = publicKeyOpenSsh?.takeIf { it.isNotBlank() }?.toByteArray(Charsets.UTF_8)
            jsch.addIdentity("wol-remote", privBytes, pubBytes, null)

            val sess = jsch.getSession(user.trim(), host.trim(), port)
            sess.setConfig("StrictHostKeyChecking", "no")
            sess.setConfig("PreferredAuthentications", "publickey")
            sess.timeout = timeoutMs
            sess.connect(timeoutMs)

            val ch = sess.openChannel("shell") as ChannelShell
            ch.setPty(true)
            ch.setPtyType("dumb", 80, 24, 640, 480)
            val input = ch.inputStream
            val output = ch.outputStream
            ch.connect(timeoutMs)

            session = sess
            channel = ch
            stdin = output

            readerThread = Thread({
                val buf = ByteArray(4096)
                try {
                    while (!closed.get()) {
                        val n = input.read(buf)
                        if (n < 0) break
                        if (n > 0) {
                            val raw = String(buf, 0, n, Charsets.UTF_8)
                            val clean = stripAnsi(raw)
                            if (clean.isNotEmpty()) onOutput(clean)
                        }
                    }
                } catch (_: Exception) {
                } finally {
                    close()
                    onClosed()
                }
            }, "wol-ssh-shell-rx")
            readerThread?.start()
        }

        fun sendLine(line: String) {
            val out = stdin ?: return
            out.write((line + "\n").toByteArray(Charsets.UTF_8))
            out.flush()
        }

        fun close() {
            if (closed.getAndSet(true)) return
            try {
                stdin?.close()
            } catch (_: Exception) {
            }
            try {
                channel?.disconnect()
            } catch (_: Exception) {
            }
            try {
                session?.disconnect()
            } catch (_: Exception) {
            }
            readerThread?.interrupt()
            stdin = null
            channel = null
            session = null
            readerThread = null
        }
    }

    private val ANSI_REGEX = Regex("\\u001B\\[[0-9;?]*[ -/]*[@-~]|\\u001B\\][^\\u0007]*\\u0007|\\r")

    private fun stripAnsi(text: String): String = ANSI_REGEX.replace(text, "")
}
