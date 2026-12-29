package dev.wolremote

import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.VpnService
import android.os.CancellationSignal
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import android.webkit.MimeTypeMap
import com.jcraft.jsch.ChannelSftp
import com.jcraft.jsch.JSch
import com.jcraft.jsch.Session
import com.jcraft.jsch.SftpATTRS
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.net.InetSocketAddress
import java.net.Socket

/**
 * Storage Access Framework (SAF) [DocumentsProvider] backed by SFTP over [WolVpnService].
 *
 * Exposes the remote PC's home directory natively inside Android's system Files app and
 * system file picker, supporting browsing, reading, editing (auto-upload on close),
 * creating, renaming, and deleting files/folders.
 */
class WolDocumentsProvider : DocumentsProvider() {

    private val sftpLock = Any()
    private var session: Session? = null
    private var sftp: ChannelSftp? = null
    private var remoteHome: String? = null
    private var uploadThread: HandlerThread? = null
    private var uploadHandler: Handler? = null

    override fun onCreate(): Boolean {
        val thread = HandlerThread("wol-saf-io").apply { start() }
        uploadThread = thread
        uploadHandler = Handler(thread.looper)
        return true
    }

    override fun shutdown() {
        synchronized(sftpLock) {
            disconnectLocked()
        }
        uploadThread?.quitSafely()
        uploadThread = null
        uploadHandler = null
        super.shutdown()
    }

    override fun queryRoots(projection: Array<out String>?): Cursor {
        val result = MatrixCursor(projection ?: DEFAULT_ROOT_PROJECTION)
        val ctx = context ?: return result
        val prefs = AppPrefs(ctx)
        if (prefs.sshPrivateKey.isNullOrBlank()) {
            return result
        }

        val row = result.newRow()
        row.add(Root.COLUMN_ROOT_ID, ROOT_ID)
        row.add(
            Root.COLUMN_FLAGS,
            Root.FLAG_SUPPORTS_CREATE or Root.FLAG_SUPPORTS_IS_CHILD,
        )
        row.add(Root.COLUMN_ICON, R.mipmap.ic_launcher)
        row.add(Root.COLUMN_TITLE, "WOL Remote PC")
        row.add(Root.COLUMN_SUMMARY, "${prefs.sshUser}@${prefs.sshHost}")
        row.add(Root.COLUMN_DOCUMENT_ID, ROOT_DOC_ID)
        row.add(Root.COLUMN_MIME_TYPES, "*/*")
        return result
    }

    override fun queryDocument(documentId: String, projection: Array<out String>?): Cursor {
        val result = MatrixCursor(projection ?: DEFAULT_DOCUMENT_PROJECTION)
        synchronized(sftpLock) {
            val ch = ensureSftpLocked()
            val path = resolveRemotePathLocked(ch, documentId)
            val attrs = try {
                ch.stat(path)
            } catch (e: Exception) {
                throw FileNotFoundException("Remote path not found: $path (${e.message})")
            }
            val displayName = if (documentId == ROOT_DOC_ID) {
                "WOL Remote PC"
            } else {
                path.substringAfterLast('/').ifEmpty { "/" }
            }
            includeEntry(result, documentId, displayName, attrs)
        }
        return result
    }

    override fun queryChildDocuments(
        parentDocumentId: String,
        projection: Array<out String>?,
        sortOrder: String?,
    ): Cursor {
        val result = MatrixCursor(projection ?: DEFAULT_DOCUMENT_PROJECTION)
        synchronized(sftpLock) {
            val ch = ensureSftpLocked()
            val parentPath = resolveRemotePathLocked(ch, parentDocumentId)
            val entries = try {
                @Suppress("UNCHECKED_CAST")
                ch.ls(parentPath) as List<ChannelSftp.LsEntry>
            } catch (e: Exception) {
                throw FileNotFoundException("Cannot list $parentPath: ${e.message}")
            }

            entries
                .filter { it.filename != "." && it.filename != ".." }
                .sortedWith(
                    compareByDescending<ChannelSftp.LsEntry> { it.attrs.isDir }
                        .thenBy(String.CASE_INSENSITIVE_ORDER) { it.filename },
                )
                .forEach { entry ->
                    val childPath = joinPath(parentPath, entry.filename)
                    includeEntry(result, childPath, entry.filename, entry.attrs)
                }
        }
        return result
    }

    override fun isChildDocument(parentDocumentId: String, documentId: String): Boolean {
        if (parentDocumentId == documentId) return false
        if (parentDocumentId == ROOT_DOC_ID) {
            val home = remoteHome ?: return documentId.startsWith("/")
            return documentId.startsWith("$home/")
        }
        val prefix = if (parentDocumentId.endsWith("/")) parentDocumentId else "$parentDocumentId/"
        return documentId.startsWith(prefix)
    }

    override fun openDocument(
        documentId: String,
        mode: String,
        signal: CancellationSignal?,
    ): ParcelFileDescriptor {
        val ctx = context ?: throw FileNotFoundException("Provider context unavailable")
        val accessMode = ParcelFileDescriptor.parseMode(mode)
        val isWrite = mode.contains('w')
        val isTruncate = mode.contains('t')

        val cacheDir = File(ctx.cacheDir, "sftp_cache").apply { mkdirs() }
        val safeName = documentId.substringAfterLast('/').ifEmpty { "file" }
            .replace(Regex("[^A-Za-z0-9._-]"), "_")
        val tempFile = File.createTempFile("wol_", "_$safeName", cacheDir)

        val remotePath: String = synchronized(sftpLock) {
            val ch = ensureSftpLocked()
            val path = resolveRemotePathLocked(ch, documentId)
            if (!isWrite || !isTruncate) {
                try {
                    FileOutputStream(tempFile).use { out ->
                        ch.get(path, out)
                    }
                } catch (e: Exception) {
                    if (!isWrite) {
                        tempFile.delete()
                        throw FileNotFoundException("Failed to download $path: ${e.message}")
                    }
                }
            }
            path
        }

        if (signal?.isCanceled == true) {
            tempFile.delete()
            throw FileNotFoundException("Operation cancelled")
        }

        val handler = uploadHandler
        if (!isWrite || handler == null) {
            return ParcelFileDescriptor.open(tempFile, accessMode)
        }

        return ParcelFileDescriptor.open(tempFile, accessMode, handler) { _ ->
            try {
                synchronized(sftpLock) {
                    val ch = ensureSftpLocked()
                    FileInputStream(tempFile).use { input ->
                        ch.put(input, remotePath, ChannelSftp.OVERWRITE)
                    }
                }
            } catch (_: Exception) {
            } finally {
                tempFile.delete()
            }
        }
    }

    override fun createDocument(
        parentDocumentId: String,
        mimeType: String,
        displayName: String,
    ): String {
        val cleanName = displayName.trim().replace('/', '_')
        if (cleanName.isEmpty()) {
            throw FileNotFoundException("Invalid document name")
        }
        synchronized(sftpLock) {
            val ch = ensureSftpLocked()
            val parentPath = resolveRemotePathLocked(ch, parentDocumentId)
            val newPath = joinPath(parentPath, cleanName)
            try {
                if (mimeType == Document.MIME_TYPE_DIR) {
                    ch.mkdir(newPath)
                } else {
                    ch.put(ByteArrayInputStream(ByteArray(0)), newPath, ChannelSftp.OVERWRITE)
                }
            } catch (e: Exception) {
                throw FileNotFoundException("Failed to create $newPath: ${e.message}")
            }
            return newPath
        }
    }

    override fun deleteDocument(documentId: String) {
        if (documentId == ROOT_DOC_ID) {
            throw FileNotFoundException("Cannot delete root directory")
        }
        synchronized(sftpLock) {
            val ch = ensureSftpLocked()
            val path = resolveRemotePathLocked(ch, documentId)
            try {
                val attrs = ch.stat(path)
                if (attrs.isDir) {
                    deleteDirRecursiveLocked(ch, path)
                } else {
                    ch.rm(path)
                }
            } catch (e: Exception) {
                throw FileNotFoundException("Failed to delete $path: ${e.message}")
            }
        }
    }

    override fun renameDocument(documentId: String, displayName: String): String {
        if (documentId == ROOT_DOC_ID) {
            throw FileNotFoundException("Cannot rename root directory")
        }
        val cleanName = displayName.trim().replace('/', '_')
        if (cleanName.isEmpty()) {
            throw FileNotFoundException("Invalid name")
        }
        synchronized(sftpLock) {
            val ch = ensureSftpLocked()
            val oldPath = resolveRemotePathLocked(ch, documentId)
            val parentPath = oldPath.substringBeforeLast('/', "")
            val newPath = joinPath(parentPath.ifEmpty { "/" }, cleanName)
            try {
                ch.rename(oldPath, newPath)
            } catch (e: Exception) {
                throw FileNotFoundException("Failed to rename $oldPath: ${e.message}")
            }
            return newPath
        }
    }

    private fun deleteDirRecursiveLocked(ch: ChannelSftp, dirPath: String) {
        @Suppress("UNCHECKED_CAST")
        val entries = ch.ls(dirPath) as List<ChannelSftp.LsEntry>
        for (entry in entries) {
            if (entry.filename == "." || entry.filename == "..") continue
            val child = joinPath(dirPath, entry.filename)
            if (entry.attrs.isDir) {
                deleteDirRecursiveLocked(ch, child)
            } else {
                ch.rm(child)
            }
        }
        ch.rmdir(dirPath)
    }

    private fun includeEntry(
        cursor: MatrixCursor,
        docId: String,
        displayName: String,
        attrs: SftpATTRS,
    ) {
        val isDir = attrs.isDir
        val mime = if (isDir) Document.MIME_TYPE_DIR else guessMimeType(displayName)
        var flags = 0
        if (isDir) {
            flags = flags or Document.FLAG_DIR_SUPPORTS_CREATE
        } else {
            flags = flags or Document.FLAG_SUPPORTS_WRITE
        }
        if (docId != ROOT_DOC_ID) {
            flags = flags or Document.FLAG_SUPPORTS_DELETE or Document.FLAG_SUPPORTS_RENAME
        }

        val row = cursor.newRow()
        row.add(Document.COLUMN_DOCUMENT_ID, docId)
        row.add(Document.COLUMN_DISPLAY_NAME, displayName)
        row.add(Document.COLUMN_MIME_TYPE, mime)
        row.add(Document.COLUMN_SIZE, attrs.size)
        row.add(Document.COLUMN_LAST_MODIFIED, attrs.mTime.toLong() * 1000L)
        row.add(Document.COLUMN_FLAGS, flags)
    }

    private fun guessMimeType(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        if (ext.isEmpty()) return "application/octet-stream"
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
            ?: "application/octet-stream"
    }

    private fun joinPath(parent: String, child: String): String =
        if (parent.endsWith("/")) "$parent$child" else "$parent/$child"

    private fun resolveRemotePathLocked(ch: ChannelSftp, documentId: String): String {
        if (documentId == ROOT_DOC_ID || documentId.isEmpty()) {
            val cached = remoteHome
            if (cached != null) return cached
            val pwd = ch.pwd()
            remoteHome = pwd
            return pwd
        }
        return documentId
    }

    private fun ensureSftpLocked(): ChannelSftp {
        val currentSftp = sftp
        val currentSession = session
        if (currentSftp != null && currentSftp.isConnected &&
            currentSession != null && currentSession.isConnected
        ) {
            try {
                currentSftp.pwd()
                return currentSftp
            } catch (_: Exception) {
                disconnectLocked()
            }
        }

        val ctx = context ?: throw FileNotFoundException("Provider context unavailable")
        val prefs = AppPrefs(ctx)
        val privKey = prefs.sshPrivateKey
            ?: throw FileNotFoundException("SSH key not configured in WOL Remote")

        ensureVpnIfPermitted(ctx, prefs)

        try {
            val jsch = JSch()
            val privBytes = privKey.toByteArray(Charsets.UTF_8)
            val pubBytes = prefs.sshPublicKey?.takeIf { it.isNotBlank() }?.toByteArray(Charsets.UTF_8)
            jsch.addIdentity("wol-remote", privBytes, pubBytes, null)

            val sess = jsch.getSession(prefs.sshUser, prefs.sshHost, prefs.sshPort)
            sess.setConfig("StrictHostKeyChecking", "no")
            sess.setConfig("PreferredAuthentications", "publickey")
            sess.timeout = CONNECT_TIMEOUT_MS
            sess.connect(CONNECT_TIMEOUT_MS)

            val ch = sess.openChannel("sftp") as ChannelSftp
            ch.connect(CONNECT_TIMEOUT_MS)

            session = sess
            sftp = ch
            remoteHome = ch.pwd()
            return ch
        } catch (e: Exception) {
            disconnectLocked()
            throw FileNotFoundException("Cannot connect to remote PC via SFTP: ${e.message}")
        }
    }

    private fun ensureVpnIfPermitted(ctx: android.content.Context, prefs: AppPrefs) {
        if (isTcpReachable(prefs.sshHost, prefs.sshPort, 400)) return
        if (!prefs.hasTunnelConfig()) return
        if (VpnService.prepare(ctx) != null) return

        val intent = Intent(ctx, WolVpnService::class.java).apply {
            action = WolVpnService.ACTION_START
            putExtra(WolVpnService.EXTRA_CLIENT_PRIV, prefs.wgPrivateKey)
            putExtra(WolVpnService.EXTRA_SERVER_PUB, prefs.serverWgPub)
            putExtra(WolVpnService.EXTRA_CLIENT_IP, prefs.wgIp)
            putExtra(WolVpnService.EXTRA_ENDPOINT_IP, prefs.endpointIp)
            putExtra(WolVpnService.EXTRA_ENDPOINT_PORT, prefs.endpointPort)
        }
        try {
            ctx.startService(intent)
        } catch (_: Exception) {
            return
        }

        val deadline = System.currentTimeMillis() + 3_500L
        while (System.currentTimeMillis() < deadline) {
            if (isTcpReachable(prefs.sshHost, prefs.sshPort, 300)) return
            try {
                Thread.sleep(200)
            } catch (_: InterruptedException) {
                return
            }
        }
    }

    private fun isTcpReachable(host: String, port: Int, timeoutMs: Int): Boolean =
        try {
            Socket().use { sock ->
                sock.connect(InetSocketAddress(host, port), timeoutMs)
            }
            true
        } catch (_: Exception) {
            false
        }

    private fun disconnectLocked() {
        try {
            sftp?.disconnect()
        } catch (_: Exception) {
        }
        try {
            session?.disconnect()
        } catch (_: Exception) {
        }
        sftp = null
        session = null
        remoteHome = null
    }

    companion object {
        const val AUTHORITY = "dev.wolremote.documents"
        private const val ROOT_ID = "wolr-pc"
        private const val ROOT_DOC_ID = "~"
        private const val CONNECT_TIMEOUT_MS = 10_000

        private val DEFAULT_ROOT_PROJECTION = arrayOf(
            Root.COLUMN_ROOT_ID,
            Root.COLUMN_FLAGS,
            Root.COLUMN_ICON,
            Root.COLUMN_TITLE,
            Root.COLUMN_SUMMARY,
            Root.COLUMN_DOCUMENT_ID,
            Root.COLUMN_MIME_TYPES,
        )

        private val DEFAULT_DOCUMENT_PROJECTION = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
        )
    }
}
