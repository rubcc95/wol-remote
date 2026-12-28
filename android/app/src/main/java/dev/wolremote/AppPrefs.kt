package dev.wolremote

import android.content.Context
import android.content.SharedPreferences

/**
 * Persistencia ligera en SharedPreferences para credenciales del Worker y SSH.
 */
class AppPrefs(context: Context) {

    private val prefs: SharedPreferences =
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    var workerUrl: String
        get() = prefs.getString(KEY_WORKER_URL, DEFAULT_WORKER_URL)
            ?.trim()
            ?.trimEnd('/')
            ?.ifEmpty { DEFAULT_WORKER_URL }
            ?: DEFAULT_WORKER_URL
        set(value) {
            val clean = value.trim().trimEnd('/').ifEmpty { DEFAULT_WORKER_URL }
            prefs.edit().putString(KEY_WORKER_URL, clean).apply()
        }

    var token: String?
        get() = prefs.getString(KEY_TOKEN, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_TOKEN).apply()
            } else {
                prefs.edit().putString(KEY_TOKEN, value.trim()).apply()
            }
        }

    var admin: Boolean
        get() = prefs.getBoolean(KEY_ADMIN, false)
        set(value) = prefs.edit().putBoolean(KEY_ADMIN, value).apply()

    var sshHost: String
        get() = prefs.getString(KEY_SSH_HOST, DEFAULT_SSH_HOST)
            ?.trim()
            ?.ifEmpty { DEFAULT_SSH_HOST }
            ?: DEFAULT_SSH_HOST
        set(value) {
            val clean = value.trim().ifEmpty { DEFAULT_SSH_HOST }
            prefs.edit().putString(KEY_SSH_HOST, clean).apply()
        }

    var sshPort: Int
        get() = prefs.getInt(KEY_SSH_PORT, DEFAULT_SSH_PORT).takeIf { it in 1..65535 } ?: DEFAULT_SSH_PORT
        set(value) {
            val safe = if (value in 1..65535) value else DEFAULT_SSH_PORT
            prefs.edit().putInt(KEY_SSH_PORT, safe).apply()
        }

    var sshUser: String
        get() = prefs.getString(KEY_SSH_USER, DEFAULT_SSH_USER)
            ?.trim()
            ?.ifEmpty { DEFAULT_SSH_USER }
            ?: DEFAULT_SSH_USER
        set(value) {
            val clean = value.trim().ifEmpty { DEFAULT_SSH_USER }
            prefs.edit().putString(KEY_SSH_USER, clean).apply()
        }

    var sshPrivateKey: String?
        get() = prefs.getString(KEY_SSH_PRIVATE_KEY, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_SSH_PRIVATE_KEY).apply()
            } else {
                prefs.edit().putString(KEY_SSH_PRIVATE_KEY, value).apply()
            }
        }

    var sshPublicKey: String?
        get() = prefs.getString(KEY_SSH_PUBLIC_KEY, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_SSH_PUBLIC_KEY).apply()
            } else {
                prefs.edit().putString(KEY_SSH_PUBLIC_KEY, value.trim()).apply()
            }
        }

    var sshBound: Boolean
        get() = prefs.getBoolean(KEY_SSH_BOUND, false)
        set(value) = prefs.edit().putBoolean(KEY_SSH_BOUND, value).apply()

    var wgPrivateKey: String?
        get() = prefs.getString(KEY_WG_PRIVATE_KEY, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_WG_PRIVATE_KEY).apply()
            } else {
                prefs.edit().putString(KEY_WG_PRIVATE_KEY, value.trim()).apply()
            }
        }

    var wgPublicKey: String?
        get() = prefs.getString(KEY_WG_PUBLIC_KEY, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_WG_PUBLIC_KEY).apply()
            } else {
                prefs.edit().putString(KEY_WG_PUBLIC_KEY, value.trim()).apply()
            }
        }

    var wgIp: String?
        get() = prefs.getString(KEY_WG_IP, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_WG_IP).apply()
            } else {
                prefs.edit().putString(KEY_WG_IP, value.trim()).apply()
            }
        }

    var serverWgPub: String?
        get() = prefs.getString(KEY_SERVER_WG_PUB, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_SERVER_WG_PUB).apply()
            } else {
                prefs.edit().putString(KEY_SERVER_WG_PUB, value.trim()).apply()
            }
        }

    var endpointIp: String?
        get() = prefs.getString(KEY_ENDPOINT_IP, null)?.takeIf { it.isNotBlank() }
        set(value) {
            if (value.isNullOrBlank()) {
                prefs.edit().remove(KEY_ENDPOINT_IP).apply()
            } else {
                prefs.edit().putString(KEY_ENDPOINT_IP, value.trim()).apply()
            }
        }

    var endpointPort: Int
        get() = prefs.getInt(KEY_ENDPOINT_PORT, DEFAULT_WG_PORT).takeIf { it in 1..65535 } ?: DEFAULT_WG_PORT
        set(value) {
            val safe = if (value in 1..65535) value else DEFAULT_WG_PORT
            prefs.edit().putInt(KEY_ENDPOINT_PORT, safe).apply()
        }

    fun hasTunnelConfig(): Boolean =
        !wgPrivateKey.isNullOrBlank() &&
            !serverWgPub.isNullOrBlank() &&
            !wgIp.isNullOrBlank() &&
            !endpointIp.isNullOrBlank()

    fun isLoggedIn(): Boolean = token != null

    fun clearAuth() {
        prefs.edit()
            .remove(KEY_TOKEN)
            .putBoolean(KEY_ADMIN, false)
            .apply()
    }

    companion object {
        private const val PREFS_NAME = "wol_remote_prefs"

        const val DEFAULT_WORKER_URL = "https://wol.rubcc95.workers.dev"
        const val DEFAULT_WEB_URL = "https://rubcc95.github.io/wol-remote"
        const val DEFAULT_SSH_HOST = "10.10.0.1"
        const val DEFAULT_SSH_PORT = 22
        const val DEFAULT_SSH_USER = "hagans"
        const val DEFAULT_WG_PORT = 51820

        private const val KEY_WORKER_URL = "worker_url"
        private const val KEY_TOKEN = "token"
        private const val KEY_ADMIN = "admin"
        private const val KEY_SSH_HOST = "ssh_host"
        private const val KEY_SSH_PORT = "ssh_port"
        private const val KEY_SSH_USER = "ssh_user"
        private const val KEY_SSH_PRIVATE_KEY = "ssh_private_key"
        private const val KEY_SSH_PUBLIC_KEY = "ssh_public_key"
        private const val KEY_SSH_BOUND = "ssh_bound"
        private const val KEY_WG_PRIVATE_KEY = "wg_private_key"
        private const val KEY_WG_PUBLIC_KEY = "wg_public_key"
        private const val KEY_WG_IP = "wg_ip"
        private const val KEY_SERVER_WG_PUB = "server_wg_pub"
        private const val KEY_ENDPOINT_IP = "endpoint_ip"
        private const val KEY_ENDPOINT_PORT = "endpoint_port"
    }
}
