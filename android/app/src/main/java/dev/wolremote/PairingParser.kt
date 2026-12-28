package dev.wolremote

import android.net.Uri
import java.net.URLDecoder
import java.net.URLEncoder

/**
 * Utilidades para analizar enlaces de vinculación (deep link, URL web o código/clave)
 * y construir los enlaces de invitación compartibles.
 */
object PairingParser {

    data class PairingInput(
        val workerUrl: String?,
        val codeOrKey: String,
        val explicitInvite: Boolean,
    )

    data class InviteLinks(
        val webUrl: String,
        val deepLink: String,
    )

    fun parse(rawInput: String): PairingInput? {
        val trimmed = rawInput.trim()
        if (trimmed.isEmpty()) return null

        // Deep link: wolremote://vincular?url=...&codigo=...
        if (trimmed.startsWith("wolremote://", ignoreCase = true)) {
            val uri = Uri.parse(trimmed)
            val url = uri.getQueryParameter("url")?.trim()?.trimEnd('/')?.takeIf { it.isNotEmpty() }
            val codigo = uri.getQueryParameter("codigo")?.trim()
                ?: uri.getQueryParameter("code")?.trim()
                ?: uri.getQueryParameter("invite")?.trim()
                ?: return null
            if (codigo.isEmpty()) return null
            return PairingInput(workerUrl = url, codeOrKey = codigo, explicitInvite = true)
        }

        // URL web: https://rubcc95.github.io/wol-remote/#invitar=<codigo>
        if (trimmed.startsWith("http://", ignoreCase = true) ||
            trimmed.startsWith("https://", ignoreCase = true)
        ) {
            val uri = Uri.parse(trimmed)
            val workerFromQuery = uri.getQueryParameter("worker")
                ?.trim()
                ?.trimEnd('/')
                ?.takeIf { it.isNotEmpty() }
                ?: uri.getQueryParameter("url")?.trim()?.trimEnd('/')?.takeIf { it.isNotEmpty() }

            val fragment = uri.fragment?.trim().orEmpty()
            val codeFromFragment = when {
                fragment.startsWith("invitar=") -> decode(fragment.substringAfter("invitar="))
                fragment.startsWith("invite=") -> decode(fragment.substringAfter("invite="))
                fragment.isNotEmpty() && !fragment.contains("=") -> decode(fragment)
                else -> null
            }
            val code = codeFromFragment?.takeIf { it.isNotBlank() }
                ?: uri.getQueryParameter("codigo")?.trim()?.takeIf { it.isNotEmpty() }
                ?: uri.getQueryParameter("code")?.trim()?.takeIf { it.isNotEmpty() }
                ?: return null

            return PairingInput(
                workerUrl = workerFromQuery,
                codeOrKey = code,
                explicitInvite = codeFromFragment != null ||
                    uri.getQueryParameter("codigo") != null ||
                    uri.getQueryParameter("code") != null,
            )
        }

        // Fragmento suelto: #invitar=<codigo> o invitar=<codigo>
        val noHash = trimmed.removePrefix("#")
        if (noHash.startsWith("invitar=") || noHash.startsWith("invite=")) {
            val code = decode(noHash.substringAfter("=")).trim()
            if (code.isEmpty()) return null
            return PairingInput(workerUrl = null, codeOrKey = code, explicitInvite = true)
        }

        // Código de invitación de un solo uso o clave maestra de administrador
        return PairingInput(workerUrl = null, codeOrKey = trimmed, explicitInvite = false)
    }

    fun buildInviteLinks(workerUrl: String, codigo: String): InviteLinks {
        val cleanWorker = workerUrl.trim().trimEnd('/').ifEmpty { AppPrefs.DEFAULT_WORKER_URL }
        val encodedWorker = URLEncoder.encode(cleanWorker, Charsets.UTF_8.name())
        val encodedCode = URLEncoder.encode(codigo, Charsets.UTF_8.name())
        val webUrl = "${AppPrefs.DEFAULT_WEB_URL}/#invitar=$encodedCode"
        val deepLink = "wolremote://vincular?url=$encodedWorker&codigo=$encodedCode"
        return InviteLinks(webUrl = webUrl, deepLink = deepLink)
    }

    private fun decode(value: String): String {
        return try {
            URLDecoder.decode(value, Charsets.UTF_8.name())
        } catch (_: Exception) {
            value
        }
    }
}
