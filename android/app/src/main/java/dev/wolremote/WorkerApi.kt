package dev.wolremote

import org.json.JSONObject
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL

/**
 * Cliente HTTP mínimo (HttpURLConnection + org.json) para el Worker de Cloudflare.
 */
object WorkerApi {

    private const val TIMEOUT_MS = 15_000

    class UnauthorizedException(message: String) : IOException(message)
    class ApiException(val statusCode: Int, message: String) : IOException(message)

    data class EstadoResult(
        val visto: Long?,
        val recogida: Boolean,
        val pcVisto: Long?,
        val pcOnline: Boolean,
        val admin: Boolean,
        val ip: String?,
    )

    sealed class CanjeResult {
        data class Success(val token: String) : CanjeResult()
        data class InvalidCode(val message: String) : CanjeResult()
        data class NetworkError(val message: String) : CanjeResult()
    }

    fun getEstado(workerUrl: String, token: String): EstadoResult {
        val body = request(workerUrl, "/estado", "GET", token, null)
        val json = JSONObject(body)
        val visto = if (json.isNull("visto")) null else json.optLong("visto")
        val pcVisto = if (json.isNull("pc_visto")) null else json.optLong("pc_visto")
        val ip = if (json.isNull("ip")) null else json.optString("ip").takeIf { it.isNotBlank() }
        return EstadoResult(
            visto = visto,
            recogida = json.optBoolean("recogida", false),
            pcVisto = pcVisto,
            pcOnline = json.optBoolean("pc_online", false),
            admin = json.optBoolean("admin", false),
            ip = ip,
        )
    }

    fun wake(workerUrl: String, token: String) {
        request(workerUrl, "/wake", "POST", token, null)
    }

    fun crearInvitacion(workerUrl: String, token: String): String {
        val body = request(workerUrl, "/invitar", "POST", token, null)
        val json = JSONObject(body)
        val codigo = json.optString("codigo").trim()
        if (codigo.isEmpty()) {
            throw IOException("Respuesta del Worker sin campo 'codigo'")
        }
        return codigo
    }

    fun canjearInvitacion(workerUrl: String, codigo: String): CanjeResult {
        return try {
            val payload = JSONObject().put("codigo", codigo).toString()
            val body = request(workerUrl, "/canjear", "POST", null, payload)
            val clave = JSONObject(body).optString("clave").trim()
            if (clave.isEmpty()) {
                CanjeResult.NetworkError("Respuesta sin clave permanente")
            } else {
                CanjeResult.Success(clave)
            }
        } catch (e: UnauthorizedException) {
            CanjeResult.InvalidCode(e.message ?: "Código no válido o ya usado")
        } catch (e: ApiException) {
            if (e.statusCode == 400 || e.statusCode == 401) {
                CanjeResult.InvalidCode(e.message ?: "Código no válido o ya usado")
            } else {
                CanjeResult.NetworkError("Error HTTP ${e.statusCode}: ${e.message}")
            }
        } catch (e: Exception) {
            CanjeResult.NetworkError(e.message ?: "Error de red")
        }
    }

    data class VincularResult(
        val ipWg: String,
        val serverWgPub: String?,
        val endpointIp: String?,
        val endpointPort: Int,
        val usuario: String,
    )

    fun crearCodigoVincular(workerUrl: String, token: String): String {
        val body = request(workerUrl, "/vincular/crear", "POST", token, null)
        val json = JSONObject(body)
        val codigo = json.optString("codigo").trim()
        if (codigo.isEmpty()) {
            throw IOException("Respuesta del Worker sin campo 'codigo'")
        }
        return codigo
    }

    fun canjearVincular(
        workerUrl: String,
        codigo: String,
        wgPublicKey: String,
        sshPublicKey: String,
        nombre: String,
    ): VincularResult {
        val payload = JSONObject()
            .put("codigo", codigo.trim())
            .put("wg_pub", wgPublicKey.trim())
            .put("ssh_pub", sshPublicKey.trim())
            .put("nombre", nombre.trim().ifEmpty { "android" })
            .toString()
        val body = request(workerUrl, "/vincular/canjear", "POST", null, payload)
        val json = JSONObject(body)
        val ipWg = json.optString("ip_wg").trim()
        if (ipWg.isEmpty()) {
            throw IOException("Respuesta de /vincular/canjear sin campo 'ip_wg'")
        }
        return VincularResult(
            ipWg = ipWg,
            serverWgPub = if (json.isNull("server_wg_pub")) null else json.optString("server_wg_pub").takeIf { it.isNotBlank() },
            endpointIp = if (json.isNull("endpoint_ip")) null else json.optString("endpoint_ip").takeIf { it.isNotBlank() },
            endpointPort = json.optInt("endpoint_port", 51820),
            usuario = json.optString("usuario", AppPrefs.DEFAULT_SSH_USER).ifBlank { AppPrefs.DEFAULT_SSH_USER },
        )
    }

    private fun request(
        workerUrl: String,
        path: String,
        method: String,
        bearerToken: String?,
        jsonBody: String?,
    ): String {
        val base = workerUrl.trim().trimEnd('/').ifEmpty { AppPrefs.DEFAULT_WORKER_URL }
        val url = URL("$base$path")
        val conn = (url.openConnection() as HttpURLConnection).apply {
            requestMethod = method
            connectTimeout = TIMEOUT_MS
            readTimeout = TIMEOUT_MS
            useCaches = false
            setRequestProperty("Accept", "application/json")
            setRequestProperty("Cache-Control", "no-store")
            if (!bearerToken.isNullOrBlank()) {
                setRequestProperty("Authorization", "Bearer $bearerToken")
            }
            if (jsonBody != null) {
                doOutput = true
                setRequestProperty("Content-Type", "application/json; charset=utf-8")
            }
        }

        try {
            if (jsonBody != null) {
                OutputStreamWriter(conn.outputStream, Charsets.UTF_8).use { writer ->
                    writer.write(jsonBody)
                }
            }

            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val text = stream?.let {
                BufferedReader(InputStreamReader(it, Charsets.UTF_8)).use { reader ->
                    reader.readText()
                }
            }.orEmpty()

            if (code == HttpURLConnection.HTTP_UNAUTHORIZED) {
                throw UnauthorizedException(extractError(text) ?: "Clave no válida (401)")
            }
            if (code !in 200..299) {
                throw ApiException(code, extractError(text) ?: "HTTP $code")
            }
            return text
        } finally {
            conn.disconnect()
        }
    }

    private fun extractError(body: String): String? {
        if (body.isBlank()) return null
        return try {
            JSONObject(body).optString("error").takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            body.take(120)
        }
    }
}
