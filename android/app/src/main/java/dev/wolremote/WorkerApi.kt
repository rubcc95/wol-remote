package dev.wolremote

import org.json.JSONObject
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL

/**
 * Minimal HTTP client (HttpURLConnection + org.json) for the Cloudflare Worker API.
 */
object WorkerApi {

    private const val TIMEOUT_MS = 15_000

    class UnauthorizedException(message: String) : IOException(message)
    class ApiException(val statusCode: Int, message: String) : IOException(message)

    data class StatusResult(
        val seen: Long?,
        val pickedUp: Boolean,
        val pcSeen: Long?,
        val pcOnline: Boolean,
        val admin: Boolean,
        val ip: String?,
        val name: String?,
    )

    sealed class RedeemResult {
        data class Success(val token: String, val admin: Boolean, val name: String?) : RedeemResult()
        data class InvalidCode(val message: String) : RedeemResult()
        data class NetworkError(val message: String) : RedeemResult()
    }

    data class PairingResult(
        val wgIp: String,
        val serverWgPub: String?,
        val endpointIp: String?,
        val endpointPort: Int,
        val user: String,
    )

    data class LogEntry(
        val id: Long,
        val event: String,
        val deviceId: String?,
        val deviceName: String?,
        val detail: String?,
        val createdAt: Long,
    )

    fun getStatus(workerUrl: String, token: String): StatusResult {
        val body = request(workerUrl, "/status", "GET", token, null)
        val json = JSONObject(body)
        val seen = if (json.isNull("seen")) null else json.optLong("seen")
        val pcSeen = if (json.isNull("pc_seen")) null else json.optLong("pc_seen")
        val ip = if (json.isNull("ip")) null else json.optString("ip").takeIf { it.isNotBlank() }
        val name = if (json.isNull("name")) null else json.optString("name").takeIf { it.isNotBlank() }
        return StatusResult(
            seen = seen,
            pickedUp = json.optBoolean("picked_up", false),
            pcSeen = pcSeen,
            pcOnline = json.optBoolean("pc_online", false),
            admin = json.optBoolean("admin", false),
            ip = ip,
            name = name,
        )
    }

    fun wake(workerUrl: String, token: String) {
        request(workerUrl, "/wake", "POST", token, null)
    }

    fun createInvite(workerUrl: String, token: String, name: String = "device", isAdmin: Boolean = false): String {
        val payload = JSONObject()
            .put("name", name.trim().ifEmpty { "device" })
            .put("admin", isAdmin)
            .toString()
        val body = request(workerUrl, "/invite", "POST", token, payload)
        val json = JSONObject(body)
        val code = json.optString("code").trim()
        if (code.isEmpty()) {
            throw IOException("Worker response missing 'code' field")
        }
        return code
    }

    fun redeemInvite(workerUrl: String, code: String): RedeemResult {
        return try {
            val payload = JSONObject().put("code", code).toString()
            val body = request(workerUrl, "/redeem", "POST", null, payload)
            val json = JSONObject(body)
            val token = json.optString("token").trim()
            if (token.isEmpty()) {
                RedeemResult.NetworkError("Response missing permanent token")
            } else {
                RedeemResult.Success(
                    token = token,
                    admin = json.optBoolean("admin", false),
                    name = if (json.isNull("name")) null else json.optString("name").takeIf { it.isNotBlank() },
                )
            }
        } catch (e: UnauthorizedException) {
            RedeemResult.InvalidCode(e.message ?: "Invalid or already used code")
        } catch (e: ApiException) {
            if (e.statusCode == 400 || e.statusCode == 401) {
                RedeemResult.InvalidCode(e.message ?: "Invalid or already used code")
            } else {
                RedeemResult.NetworkError("HTTP ${e.statusCode}: ${e.message}")
            }
        } catch (e: Exception) {
            RedeemResult.NetworkError(e.message ?: "Network error")
        }
    }

    fun createPairingCode(workerUrl: String, token: String): String {
        val body = request(workerUrl, "/pair/create", "POST", token, null)
        val json = JSONObject(body)
        val code = json.optString("code").trim()
        if (code.isEmpty()) {
            throw IOException("Worker response missing 'code' field")
        }
        return code
    }

    fun redeemPairing(
        workerUrl: String,
        code: String,
        wgPublicKey: String,
        sshPublicKey: String,
        name: String,
    ): PairingResult {
        val payload = JSONObject()
            .put("code", code.trim())
            .put("wg_pub", wgPublicKey.trim())
            .put("ssh_pub", sshPublicKey.trim())
            .put("name", name.trim().ifEmpty { "android" })
            .toString()
        val body = request(workerUrl, "/pair/redeem", "POST", null, payload)
        val json = JSONObject(body)
        val wgIp = json.optString("wg_ip").trim()
        if (wgIp.isEmpty()) {
            throw IOException("/pair/redeem response missing 'wg_ip' field")
        }
        return PairingResult(
            wgIp = wgIp,
            serverWgPub = if (json.isNull("server_wg_pub")) null else json.optString("server_wg_pub").takeIf { it.isNotBlank() },
            endpointIp = if (json.isNull("endpoint_ip")) null else json.optString("endpoint_ip").takeIf { it.isNotBlank() },
            endpointPort = json.optInt("endpoint_port", AppPrefs.DEFAULT_WG_PORT),
            user = json.optString("user", AppPrefs.DEFAULT_SSH_USER).ifBlank { AppPrefs.DEFAULT_SSH_USER },
        )
    }

    fun logSsh(workerUrl: String, token: String, detail: String) {
        try {
            val payload = JSONObject().put("detail", detail).toString()
            request(workerUrl, "/log/ssh", "POST", token, payload)
        } catch (_: Exception) {
            // Best-effort audit log.
        }
    }

    fun getLogs(workerUrl: String, token: String, limit: Int = 50): List<LogEntry> {
        val body = request(workerUrl, "/logs?limit=$limit", "GET", token, null)
        val arr = JSONObject(body).optJSONArray("logs") ?: return emptyList()
        val out = ArrayList<LogEntry>(arr.length())
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            out.add(
                LogEntry(
                    id = obj.optLong("id", 0L),
                    event = obj.optString("event", "event"),
                    deviceId = if (obj.isNull("device_id")) null else obj.optString("device_id").takeIf { it.isNotBlank() },
                    deviceName = if (obj.isNull("device_name")) null else obj.optString("device_name").takeIf { it.isNotBlank() },
                    detail = if (obj.isNull("detail")) null else obj.optString("detail").takeIf { it.isNotBlank() },
                    createdAt = obj.optLong("created_at", 0L),
                ),
            )
        }
        return out
    }

    private fun request(
        workerUrl: String,
        path: String,
        method: String,
        bearerToken: String?,
        jsonBody: String?,
    ): String {
        val base = workerUrl.trim().trimEnd('/')
        if (base.isEmpty()) {
            throw IllegalArgumentException("Missing Worker URL")
        }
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
                throw UnauthorizedException(extractError(text) ?: "Invalid key (401)")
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
