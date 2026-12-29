package dev.wolremote

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Minimal pure Kotlin Android activity (Views/XML, no Rune).
 *
 * Loads the tiny `boringtun` JNI library (`libwol_app.so`) inside
 * [WolVpnService] so the app works just like bare `wolr`:
 * - Tap Connect: wakes PC if offline -> auto-pairs WG+SSH keys -> starts WireGuard VPN -> opens SSH.
 * - Invite / Admin access (admin only): QR code + Web & Android links.
 * - Shutdown (PC online): runs `systemctl poweroff` directly over SSH.
 * - Built-in SSH terminal powered by JSch over the integrated WireGuard tunnel.
 */
class MainActivity : Activity() {

    private lateinit var prefs: AppPrefs
    private val mainHandler = Handler(Looper.getMainLooper())
    private val executor: ExecutorService = Executors.newCachedThreadPool()

    // Views — header and sections
    private lateinit var sectionLogin: LinearLayout
    private lateinit var sectionPanel: LinearLayout

    // Views — no-access / pairing status
    private lateinit var tvLoginMessage: TextView

    // Views — status and main actions
    private lateinit var btnRefresh: Button
    private lateinit var dotPi: View
    private lateinit var tvPiStatus: TextView
    private lateinit var dotPc: View
    private lateinit var tvPcStatus: TextView
    private lateinit var tvStatusMessage: TextView
    private lateinit var btnWake: Button
    private lateinit var btnDisconnect: Button

    // Views — admin invite
    private lateinit var cardAdmin: LinearLayout
    private lateinit var etInviteName: EditText
    private lateinit var btnCreateInvite: Button
    private lateinit var btnAdminAccess: Button
    private lateinit var layoutInviteResult: LinearLayout
    private lateinit var ivQrCode: ImageView
    private lateinit var btnQrWeb: Button
    private lateinit var btnQrDeep: Button
    private lateinit var btnShareDeep: Button
    private lateinit var btnShareWeb: Button
    private lateinit var btnShareWolr: Button
    private lateinit var btnLogs: Button
    private lateinit var layoutLogs: LinearLayout
    private lateinit var btnRefreshLogs: Button
    private lateinit var tvLogsOutput: TextView

    // Views — integrated SSH terminal (automatic setup + VPN)
    private lateinit var tvSshBindStatus: TextView
    private lateinit var btnQuickShutdown: Button
    private lateinit var btnQuickUptime: Button
    private lateinit var btnQuickDf: Button
    private lateinit var btnQuickFree: Button
    private lateinit var terminalScroll: ScrollView
    private lateinit var tvTerminalOutput: TextView
    private lateinit var etCommand: EditText
    private lateinit var btnRunCmd: Button
    private lateinit var btnClearTerm: Button

    // UI state
    private var wakeSentAtMs: Long? = null
    private var lastPcOnline: Boolean = false
    private var sshConnected: Boolean = false
    private var vpnStarted: Boolean = false
    private var shellSession: SshClient.InteractiveShell? = null
    private var pendingSshCommand: String? = null
    private var inviteWebUrl: String = ""
    private var inviteDeepLink: String = ""
    private var inviteWolrCmd: String = ""
    private var qrShowingWeb: Boolean = true
    private var isResumed: Boolean = false
    @Volatile
    private var sshAutoInProgress: Boolean = false
    @Volatile
    private var connectFlowInProgress: Boolean = false
    private val pollRunnable = Runnable { refreshStatus() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)

        prefs = AppPrefs(this)
        bindViews()
        setupListeners()
        loadPrefsIntoFields()
        renderScreen()

        handleDeepLinkIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleDeepLinkIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        isResumed = true
        if (prefs.isLoggedIn()) {
            refreshStatus()
        }
    }

    override fun onPause() {
        super.onPause()
        isResumed = false
        mainHandler.removeCallbacks(pollRunnable)
    }

    override fun onDestroy() {
        shellSession?.close()
        shellSession = null
        mainHandler.removeCallbacksAndMessages(null)
        executor.shutdownNow()
        super.onDestroy()
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_VPN_PERMISSION) {
            val cmd = pendingSshCommand
            pendingSshCommand = null
            if (resultCode == RESULT_OK) {
                startVpnServiceNow()
                if (!cmd.isNullOrBlank()) {
                    mainHandler.postDelayed({ executeSshCommandDirect(cmd) }, VPN_HANDSHAKE_WAIT_MS)
                }
            } else {
                appendTerminal("[vpn] Permission denied. Enable VPN to reach 10.10.0.1 over WireGuard.\n")
                showStatusMessage("VPN permission denied.")
            }
        }
    }

    private fun bindViews() {
        sectionLogin = findViewById(R.id.sectionLogin)
        sectionPanel = findViewById(R.id.sectionPanel)

        tvLoginMessage = findViewById(R.id.tvLoginMessage)

        btnRefresh = findViewById(R.id.btnRefresh)
        dotPi = findViewById(R.id.dotPi)
        tvPiStatus = findViewById(R.id.tvPiStatus)
        dotPc = findViewById(R.id.dotPc)
        tvPcStatus = findViewById(R.id.tvPcStatus)
        tvStatusMessage = findViewById(R.id.tvStatusMessage)
        btnWake = findViewById(R.id.btnWake)
        btnDisconnect = findViewById(R.id.btnDisconnect)

        cardAdmin = findViewById(R.id.cardAdmin)
        etInviteName = findViewById(R.id.etInviteName)
        btnCreateInvite = findViewById(R.id.btnCreateInvite)
        btnAdminAccess = findViewById(R.id.btnAdminAccess)
        layoutInviteResult = findViewById(R.id.layoutInviteResult)
        ivQrCode = findViewById(R.id.ivQrCode)
        btnQrWeb = findViewById(R.id.btnQrWeb)
        btnQrDeep = findViewById(R.id.btnQrDeep)
        btnShareDeep = findViewById(R.id.btnShareDeep)
        btnShareWeb = findViewById(R.id.btnShareWeb)
        btnShareWolr = findViewById(R.id.btnShareWolr)
        btnLogs = findViewById(R.id.btnLogs)
        layoutLogs = findViewById(R.id.layoutLogs)
        btnRefreshLogs = findViewById(R.id.btnRefreshLogs)
        tvLogsOutput = findViewById(R.id.tvLogsOutput)

        tvSshBindStatus = findViewById(R.id.tvSshBindStatus)
        btnQuickShutdown = findViewById(R.id.btnQuickShutdown)
        btnQuickUptime = findViewById(R.id.btnQuickUptime)
        btnQuickDf = findViewById(R.id.btnQuickDf)
        btnQuickFree = findViewById(R.id.btnQuickFree)
        terminalScroll = findViewById(R.id.terminalScroll)
        tvTerminalOutput = findViewById(R.id.tvTerminalOutput)
        etCommand = findViewById(R.id.etCommand)
        btnRunCmd = findViewById(R.id.btnRunCmd)
        btnClearTerm = findViewById(R.id.btnClearTerm)
    }

    private fun setupListeners() {
        btnRefresh.setOnClickListener { refreshStatus() }
        btnWake.setOnClickListener { connectFlow("uptime") }
        btnDisconnect.setOnClickListener { disconnectSsh() }

        btnCreateInvite.setOnClickListener { createInvite(etInviteName.text.toString().trim(), isAdmin = false) }
        btnAdminAccess.setOnClickListener { createInvite(etInviteName.text.toString().trim(), isAdmin = true) }
        btnQrWeb.setOnClickListener {
            qrShowingWeb = true
            renderQr()
        }
        btnQrDeep.setOnClickListener {
            qrShowingWeb = false
            renderQr()
        }
        btnShareDeep.setOnClickListener { shareText("WOL Remote invite (Android)", inviteDeepLink) }
        btnShareWeb.setOnClickListener { shareText("WOL Remote invite (web)", inviteWebUrl) }
        btnShareWolr.setOnClickListener { shareText("WOL Remote CLI command", inviteWolrCmd) }
        btnLogs.setOnClickListener { toggleLogs() }
        btnRefreshLogs.setOnClickListener { loadLogs() }

        btnQuickShutdown.setOnClickListener { confirmShutdown() }
        btnQuickUptime.setOnClickListener { runSshCommand("uptime") }
        btnQuickDf.setOnClickListener { runSshCommand("df -h") }
        btnQuickFree.setOnClickListener { runSshCommand("free -h") }

        btnRunCmd.setOnClickListener {
            val cmd = etCommand.text.toString().trim()
            if (cmd.isNotEmpty()) {
                etCommand.setText("")
                runSshCommand(cmd)
            }
        }
        etCommand.setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_SEND || actionId == EditorInfo.IME_ACTION_DONE) {
                val cmd = etCommand.text.toString().trim()
                if (cmd.isNotEmpty()) {
                    etCommand.setText("")
                    runSshCommand(cmd)
                }
                true
            } else {
                false
            }
        }
        btnClearTerm.setOnClickListener {
            tvTerminalOutput.text = ""
        }
    }

    private fun loadPrefsIntoFields() {
        updateSshBindStatusLabel()
        updatePrimaryButtonLabel()
    }

    private fun updatePrimaryButtonLabel() {
        val connected = sshConnected || vpnStarted
        btnWake.visibility = if (connected) View.GONE else View.VISIBLE
        btnDisconnect.visibility = if (connected) View.VISIBLE else View.GONE
        btnWake.text = when {
            connectFlowInProgress -> "Connecting…"
            lastPcOnline -> "Connect (VPN + SSH)"
            else -> "Wake & Connect"
        }
    }

    private fun disconnectSsh() {
        shellSession?.close()
        shellSession = null
        stopVpnService()
        sshConnected = false
        wakeSentAtMs = null
        updatePrimaryButtonLabel()
        updateSshBindStatusLabel()
        renderPcStatus(lastPcOnline, null)
        showStatusMessage("Disconnected (PC stays on).")
        appendTerminal("[vpn] Disconnected.\n")
    }

    private fun updateSshBindStatusLabel() {
        tvSshBindStatus.text = when {
            sshAutoInProgress -> "Pairing WG/SSH…"
            vpnStarted && prefs.sshBound -> "VPN active · ${prefs.wgIp ?: prefs.sshHost}"
            prefs.sshBound && prefs.hasTunnelConfig() -> "Ready · ${prefs.wgIp ?: prefs.sshHost}"
            prefs.sshBound && !prefs.sshPrivateKey.isNullOrBlank() -> "SSH ready · ${prefs.wgIp ?: prefs.sshHost}"
            prefs.admin -> "Pending auto-pair…"
            else -> "Admin only"
        }
    }

    private fun renderScreen() {
        val loggedIn = prefs.isLoggedIn()
        sectionLogin.visibility = if (loggedIn) View.GONE else View.VISIBLE
        sectionPanel.visibility = if (loggedIn) View.VISIBLE else View.GONE
        cardAdmin.visibility = if (loggedIn && prefs.admin) View.VISIBLE else View.GONE
        if (!loggedIn || !prefs.admin) {
            layoutLogs.visibility = View.GONE
            btnLogs.text = "View logs"
        }
    }

    private fun toggleLogs() {
        val opening = layoutLogs.visibility != View.VISIBLE
        layoutLogs.visibility = if (opening) View.VISIBLE else View.GONE
        btnLogs.text = if (opening) "Hide logs" else "View logs"
        if (opening) loadLogs()
    }

    private fun loadLogs() {
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl
        btnRefreshLogs.isEnabled = false
        tvLogsOutput.text = "Loading…"

        executor.execute {
            try {
                val logs = WorkerApi.getLogs(workerUrl, token, 50)
                val fmt = SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.getDefault())
                val text = if (logs.isEmpty()) {
                    "No logs yet."
                } else {
                    logs.joinToString("\n\n") { entry ->
                        val ts = if (entry.createdAt > 0L) fmt.format(Date(entry.createdAt)) else ""
                        val actor = entry.deviceName ?: entry.deviceId ?: "—"
                        val detail = entry.detail?.let { " · $it" }.orEmpty()
                        "$ts  [${entry.event}]\n$actor$detail"
                    }
                }
                runOnUi {
                    btnRefreshLogs.isEnabled = true
                    tvLogsOutput.text = text
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    btnRefreshLogs.isEnabled = true
                    prefs.clearAuth()
                    tvLoginMessage.text = "Invalid admin key."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    btnRefreshLogs.isEnabled = true
                    tvLogsOutput.text = "Failed to load logs: ${e.message ?: "error"}"
                }
            }
        }
    }

    private fun handleDeepLinkIntent(intent: Intent?) {
        val data = intent?.data ?: return
        if (data.scheme != "wolremote") return
        val parsed = PairingParser.parse(data.toString()) ?: run {
            toast("Invalid pairing link")
            return
        }
        intent.data = null
        val url = parsed.workerUrl?.trim().orEmpty()
        if (url.isEmpty()) {
            tvLoginMessage.text = "El enlace no incluye la URL del Worker."
            toast("Missing Worker URL in link")
            return
        }
        prefs.workerUrl = url
        redeemOrUseToken(parsed)
    }

    private fun redeemOrUseToken(parsed: PairingParser.PairingInput) {
        val workerUrl = prefs.workerUrl
        if (workerUrl.isBlank()) {
            tvLoginMessage.text = "Falta la URL del Worker."
            return
        }
        tvLoginMessage.text = "Vinculando…"

        executor.execute {
            val result = WorkerApi.redeemInvite(workerUrl, parsed.codeOrKey)
            runOnUi {
                when (result) {
                    is WorkerApi.RedeemResult.Success -> {
                        prefs.token = result.token
                        prefs.admin = result.admin
                        renderScreen()
                        showStatusMessage("Device paired.")
                        refreshStatus()
                    }
                    is WorkerApi.RedeemResult.InvalidCode -> {
                        if (parsed.explicitInvite) {
                            prefs.clearAuth()
                            renderScreen()
                            tvLoginMessage.text = "This invite code has already been used or is invalid."
                        } else {
                            // May be the master admin key or an existing permanent token.
                            prefs.token = parsed.codeOrKey
                            renderScreen()
                            refreshStatus()
                        }
                    }
                    is WorkerApi.RedeemResult.NetworkError -> {
                        tvLoginMessage.text = "Could not reach Worker: ${result.message}"
                    }
                }
            }
        }
    }

    private fun refreshStatus() {
        mainHandler.removeCallbacks(pollRunnable)
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl

        executor.execute {
            try {
                val status = WorkerApi.getStatus(workerUrl, token)
                runOnUi {
                    prefs.admin = status.admin
                    lastPcOnline = status.pcOnline || sshConnected
                    cardAdmin.visibility = if (status.admin) View.VISIBLE else View.GONE
                    renderPiStatus(status.seen)
                    renderPcStatus(status.pcOnline, status.pcSeen)
                    updatePrimaryButtonLabel()

                    if (status.admin && !prefs.sshBound) {
                        ensureSshConfiguredAuto(onReady = null)
                    } else {
                        updateSshBindStatusLabel()
                    }

                    val sentAt = wakeSentAtMs
                    if (status.pcOnline && sentAt != null) {
                        wakeSentAtMs = null
                        showStatusMessage("PC is online.")
                    } else if (sentAt != null) {
                        if (status.pickedUp) {
                            wakeSentAtMs = null
                            showStatusMessage("PC is booting.")
                        } else if (System.currentTimeMillis() - sentAt > WAKE_TIMEOUT_MS) {
                            showStatusMessage("Taking longer than usual. Waiting for response…")
                        }
                    }
                    scheduleNextPoll()
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    prefs.clearAuth()
                    wakeSentAtMs = null
                    tvLoginMessage.text = "Invalid key. Please enter it again."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    dotPi.setBackgroundResource(R.drawable.dot_offline)
                    tvPiStatus.text = "Unable to check status (${e.message ?: "error"})"
                    scheduleNextPoll()
                }
            }
        }
    }

    private fun scheduleNextPoll() {
        if (!isResumed || !prefs.isLoggedIn()) return
        val delay = if (wakeSentAtMs != null) POLL_FAST_MS else POLL_NORMAL_MS
        mainHandler.postDelayed(pollRunnable, delay)
    }

    private fun renderPiStatus(seen: Long?) {
        val online = seen != null && seen <= PI_ONLINE_SEC
        dotPi.setBackgroundResource(if (online) R.drawable.dot_online else R.drawable.dot_offline)
        tvPiStatus.text = when {
            seen == null -> "Raspberry Pi: no heartbeat yet"
            online -> "Raspberry Pi: listening (${formatAgo(seen)} ago)"
            else -> "Raspberry Pi: offline (${formatAgo(seen)} ago)"
        }
    }

    private fun renderPcStatus(pcOnline: Boolean, pcSeen: Long?) {
        val online = sshConnected || pcOnline
        dotPc.setBackgroundResource(if (online) R.drawable.dot_online else R.drawable.dot_offline)
        tvPcStatus.text = when {
            sshConnected && pcOnline && pcSeen != null -> "PC: online (${formatAgo(pcSeen)} ago · SSH)"
            sshConnected -> "PC: online (SSH)"
            pcSeen == null -> "PC: no heartbeat yet"
            pcOnline -> "PC: online (${formatAgo(pcSeen)} ago)"
            else -> "PC: offline (${formatAgo(pcSeen)} ago)"
        }
    }

    private fun showStatusMessage(msg: String) {
        tvStatusMessage.text = msg
        tvStatusMessage.visibility = if (msg.isBlank()) View.GONE else View.VISIBLE
    }

    /**
     * Same one-click flow as bare `wolr`:
     * 1. Auto-generate & register WireGuard + SSH keys if missing (/pair/create -> /pair/redeem).
     * 2. Start the integrated boringtun VPN service (WolVpnService).
     * 3. Try SSH directly FIRST (does not depend on pc-sync.sh heartbeat!).
     * 4. Only if SSH is unreachable, call /wake and retry SSH until the PC responds.
     */
    private fun connectFlow(commandAfterConnect: String) {
        if (connectFlowInProgress) return
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl

        if (prefs.sshPrivateKey.isNullOrBlank() || !prefs.sshBound || !prefs.hasTunnelConfig()) {
            if (!prefs.admin) {
                showStatusMessage("SSH is admin-only.")
                return
            }
            showStatusMessage("Configuring WireGuard + SSH…")
            ensureSshConfiguredAuto {
                if (prefs.hasTunnelConfig()) {
                    connectFlow(commandAfterConnect)
                } else {
                    showStatusMessage("Server WireGuard config missing (pc-sync.sh hasn't sent a heartbeat yet).")
                    appendTerminal("[auto] Missing server_wg_pub/endpoint_ip from Worker. Run pc-sync.sh on the PC once.\n")
                }
            }
            return
        }

        if (prefs.hasTunnelConfig() && !vpnStarted) {
            val prepIntent = VpnService.prepare(this)
            if (prepIntent != null) {
                pendingSshCommand = commandAfterConnect
                startActivityForResult(prepIntent, REQ_VPN_PERMISSION)
                return
            }
            startVpnServiceNow()
        }

        val privKey = prefs.sshPrivateKey ?: run {
            showStatusMessage("Missing SSH private key.")
            return
        }
        val host = prefs.sshHost
        val port = prefs.sshPort
        val user = prefs.sshUser
        val pubKey = prefs.sshPublicKey

        connectFlowInProgress = true
        btnWake.isEnabled = false
        updatePrimaryButtonLabel()
        showStatusMessage("Connecting directly via SSH…")
        appendTerminal("\n$ $commandAfterConnect\n")

        executor.execute {
            try {
                // Brief wait if VPN just started
                Thread.sleep(800)

                val firstAttempt = try {
                    SshClient.execCommand(
                        host = host,
                        port = port,
                        user = user,
                        privateKeyOpenSsh = privKey,
                        publicKeyOpenSsh = pubKey,
                        command = commandAfterConnect,
                        timeoutMs = 4_000,
                    )
                } catch (_: Exception) {
                    null
                }

                if (firstAttempt != null) {
                    WorkerApi.logSsh(workerUrl, token, "android ssh: $commandAfterConnect")
                    runOnUi {
                        sshConnected = true
                        lastPcOnline = true
                        wakeSentAtMs = null
                        connectFlowInProgress = false
                        btnWake.isEnabled = true
                        renderPcStatus(lastPcOnline, null)
                        updatePrimaryButtonLabel()
                        showStatusMessage("PC online — connected via SSH.")
                        if (firstAttempt.stdout.isNotBlank()) appendTerminal(firstAttempt.stdout.trimEnd() + "\n")
                        if (firstAttempt.stderr.isNotBlank()) appendTerminal("[stderr] " + firstAttempt.stderr.trimEnd() + "\n")
                        if (firstAttempt.exitStatus != 0) appendTerminal("[exit ${firstAttempt.exitStatus}]\n")
                    }
                    return@execute
                }

                // Direct SSH failed -> send Wake-on-LAN and retry SSH directly (no heartbeat dependency)
                runOnUi {
                    wakeSentAtMs = System.currentTimeMillis()
                    showStatusMessage("PC unreachable — sending Wake-on-LAN…")
                }
                WorkerApi.wake(workerUrl, token)

                val startMs = System.currentTimeMillis()
                val deadline = startMs + CONNECT_WAIT_MS
                var connectedResult: SshClient.CommandResult? = null
                while (connectedResult == null && System.currentTimeMillis() < deadline) {
                    val elapsed = (System.currentTimeMillis() - startMs) / 1000
                    runOnUi {
                        showStatusMessage("Waiting for SSH… (${elapsed}s)")
                    }
                    Thread.sleep(POLL_FAST_MS)
                    connectedResult = try {
                        SshClient.execCommand(
                            host = host,
                            port = port,
                            user = user,
                            privateKeyOpenSsh = privKey,
                            publicKeyOpenSsh = pubKey,
                            command = commandAfterConnect,
                            timeoutMs = 4_000,
                        )
                    } catch (_: Exception) {
                        null
                    }
                }

                if (connectedResult == null) {
                    throw IllegalStateException("PC did not respond over SSH within ${CONNECT_WAIT_MS / 1000}s")
                }

                WorkerApi.logSsh(workerUrl, token, "android ssh: $commandAfterConnect")
                val res = connectedResult
                runOnUi {
                    sshConnected = true
                    lastPcOnline = true
                    wakeSentAtMs = null
                    connectFlowInProgress = false
                    btnWake.isEnabled = true
                    renderPcStatus(lastPcOnline, null)
                    updatePrimaryButtonLabel()
                    showStatusMessage("PC online — connected via SSH.")
                    if (res.stdout.isNotBlank()) appendTerminal(res.stdout.trimEnd() + "\n")
                    if (res.stderr.isNotBlank()) appendTerminal("[stderr] " + res.stderr.trimEnd() + "\n")
                    if (res.exitStatus != 0) appendTerminal("[exit ${res.exitStatus}]\n")
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    connectFlowInProgress = false
                    btnWake.isEnabled = true
                    prefs.clearAuth()
                    tvLoginMessage.text = "Invalid key. Please enter it again."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    sshConnected = false
                    connectFlowInProgress = false
                    btnWake.isEnabled = true
                    updatePrimaryButtonLabel()
                    showStatusMessage("Connect failed: ${e.message ?: "error"}")
                }
            }
        }
    }

    private fun startVpnServiceNow() {
        val priv = prefs.wgPrivateKey ?: return
        val srvPub = prefs.serverWgPub ?: return
        val clientIp = prefs.wgIp ?: return
        val epIp = prefs.endpointIp ?: return
        val epPort = prefs.endpointPort

        val intent = Intent(this, WolVpnService::class.java).apply {
            action = WolVpnService.ACTION_START
            putExtra(WolVpnService.EXTRA_CLIENT_PRIV, priv)
            putExtra(WolVpnService.EXTRA_SERVER_PUB, srvPub)
            putExtra(WolVpnService.EXTRA_CLIENT_IP, clientIp)
            putExtra(WolVpnService.EXTRA_ENDPOINT_IP, epIp)
            putExtra(WolVpnService.EXTRA_ENDPOINT_PORT, epPort)
        }
        startService(intent)
        vpnStarted = true
        updateSshBindStatusLabel()
        updatePrimaryButtonLabel()
        appendTerminal("[vpn] WireGuard tunnel starting ($clientIp -> $epIp:$epPort)…\n")
    }

    private fun stopVpnService() {
        if (!vpnStarted) return
        val intent = Intent(this, WolVpnService::class.java).apply {
            action = WolVpnService.ACTION_STOP
        }
        startService(intent)
        vpnStarted = false
        updateSshBindStatusLabel()
        updatePrimaryButtonLabel()
    }

    private fun ensureVpnAndRun(command: String) {
        if (!prefs.hasTunnelConfig()) {
            executeSshCommandDirect(command)
            return
        }
        if (vpnStarted) {
            executeSshCommandDirect(command)
            return
        }
        val prepIntent = VpnService.prepare(this)
        if (prepIntent != null) {
            pendingSshCommand = command
            startActivityForResult(prepIntent, REQ_VPN_PERMISSION)
        } else {
            startVpnServiceNow()
            mainHandler.postDelayed({ executeSshCommandDirect(command) }, VPN_HANDSHAKE_WAIT_MS)
        }
    }

    private fun createInvite(name: String, isAdmin: Boolean) {
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl
        btnCreateInvite.isEnabled = false
        btnAdminAccess.isEnabled = false

        executor.execute {
            try {
                val code = WorkerApi.createInvite(workerUrl, token, name = name, isAdmin = isAdmin)
                val links = PairingParser.buildInviteLinks(workerUrl, code)
                runOnUi {
                    btnCreateInvite.isEnabled = true
                    btnAdminAccess.isEnabled = true
                    inviteWebUrl = links.webUrl
                    inviteDeepLink = links.deepLink
                    inviteWolrCmd = "wolr login $workerUrl $code"
                    layoutInviteResult.visibility = View.VISIBLE
                    qrShowingWeb = true
                    renderQr()
                    val suffix = if (name.isNotEmpty()) " for $name" else ""
                    toast(if (isAdmin) "Admin invite created$suffix" else "Invite created$suffix")
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    btnCreateInvite.isEnabled = true
                    btnAdminAccess.isEnabled = true
                    prefs.clearAuth()
                    tvLoginMessage.text = "Invalid admin key."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    btnCreateInvite.isEnabled = true
                    btnAdminAccess.isEnabled = true
                    toast("Failed to create invite: ${e.message ?: "error"}")
                }
            }
        }
    }

    private fun renderQr() {
        val target = if (qrShowingWeb) inviteWebUrl else inviteDeepLink
        if (target.isBlank()) return
        val bmp = QrGenerator.generate(target, 512)
        if (bmp != null) {
            ivQrCode.setImageBitmap(bmp)
        } else {
            toast("Failed to generate QR code")
        }
        btnQrWeb.alpha = if (qrShowingWeb) 1.0f else 0.55f
        btnQrDeep.alpha = if (qrShowingWeb) 0.55f else 1.0f
    }

    private fun confirmShutdown() {
        AlertDialog.Builder(this)
            .setTitle("Shutdown PC")
            .setMessage("Runs 'systemctl poweroff' directly over SSH on ${prefs.sshUser}@${prefs.sshHost}:${prefs.sshPort}.")
            .setPositiveButton("Shutdown") { _, _ -> runSshCommand("systemctl poweroff") }
            .setNegativeButton("Cancel", null)
            .show()
    }

    /**
     * Auto-generates SSH + WireGuard keys and registers them on the Worker
     * via /pair/create -> /pair/redeem (admin only).
     */
    private fun ensureSshConfiguredAuto(onReady: (() -> Unit)?) {
        if (sshAutoInProgress) return
        if (prefs.sshBound && prefs.hasTunnelConfig()) {
            onReady?.invoke()
            return
        }
        if (!prefs.admin) {
            onReady?.invoke()
            return
        }
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl
        val deviceName = (Build.MODEL ?: "android")
            .replace(Regex("[^a-zA-Z0-9._-]"), "-")
            .take(32)
            .ifBlank { "android" }

        sshAutoInProgress = true
        updateSshBindStatusLabel()

        executor.execute {
            try {
                var sshPriv = prefs.sshPrivateKey
                var sshPub = prefs.sshPublicKey
                if (sshPriv.isNullOrBlank() || sshPub.isNullOrBlank()) {
                    val kp = SshClient.generateKeypair("wol-remote-$deviceName")
                    sshPriv = kp.privateKeyOpenSsh
                    sshPub = kp.publicKeyOpenSsh
                    prefs.sshPrivateKey = sshPriv
                    prefs.sshPublicKey = sshPub
                }

                var wgPriv = prefs.wgPrivateKey
                var wgPub = prefs.wgPublicKey
                if (wgPriv.isNullOrBlank() || wgPub.isNullOrBlank()) {
                    val wg = WgKeypair.generate()
                    wgPriv = wg.privateKeyBase64
                    wgPub = wg.publicKeyBase64
                    prefs.wgPrivateKey = wgPriv
                    prefs.wgPublicKey = wgPub
                }

                val code = WorkerApi.createPairingCode(workerUrl, token)
                val res = WorkerApi.redeemPairing(
                    workerUrl = workerUrl,
                    code = code,
                    wgPublicKey = wgPub,
                    sshPublicKey = sshPub,
                    name = deviceName,
                )

                runOnUi {
                    prefs.wgIp = res.wgIp
                    prefs.serverWgPub = res.serverWgPub
                    prefs.endpointIp = res.endpointIp
                    prefs.endpointPort = res.endpointPort
                    prefs.sshUser = res.user
                    prefs.sshBound = true
                    sshAutoInProgress = false
                    updateSshBindStatusLabel()
                    appendTerminal("[auto] Paired WireGuard+SSH (${res.wgIp}, user ${res.user}).\n")
                    onReady?.invoke()
                }
            } catch (e: Exception) {
                runOnUi {
                    sshAutoInProgress = false
                    tvSshBindStatus.text = "Pairing error"
                    appendTerminal("[auto error] ${e.message ?: e.javaClass.simpleName}\n")
                }
            }
        }
    }

    private fun runSshCommand(command: String) {
        if (prefs.sshPrivateKey.isNullOrBlank() || !prefs.sshBound || !prefs.hasTunnelConfig()) {
            ensureSshConfiguredAuto {
                ensureVpnAndRun(command)
            }
            appendTerminal("\n$ $command\n[auto] Pairing WireGuard+SSH automatically…\n")
            return
        }
        ensureVpnAndRun(command)
    }

    private fun executeSshCommandDirect(command: String) {
        val privKey = prefs.sshPrivateKey ?: run {
            appendTerminal("[ssh error] Missing SSH private key.\n")
            return
        }
        val host = prefs.sshHost
        val port = prefs.sshPort
        val user = prefs.sshUser
        val pubKey = prefs.sshPublicKey
        val token = prefs.token
        val workerUrl = prefs.workerUrl

        btnRunCmd.isEnabled = false
        executor.execute {
            try {
                val active = shellSession
                if (active != null && active.isConnected()) {
                    active.sendLine(command)
                    runOnUi { btnRunCmd.isEnabled = true }
                    return@execute
                }

                if (!token.isNullOrBlank()) {
                    WorkerApi.logSsh(workerUrl, token, "android ssh: shell")
                }

                val shell = SshClient.InteractiveShell(
                    host = host,
                    port = port,
                    user = user,
                    privateKeyOpenSsh = privKey,
                    publicKeyOpenSsh = pubKey,
                    onOutput = { text ->
                        runOnUi { appendTerminal(text) }
                    },
                    onClosed = {
                        runOnUi {
                            shellSession = null
                            appendTerminal("\n[ssh] Shell closed.\n")
                        }
                    },
                )
                shell.connect(timeoutMs = 10_000)
                shellSession = shell
                runOnUi {
                    sshConnected = true
                    lastPcOnline = true
                    btnRunCmd.isEnabled = true
                    updatePrimaryButtonLabel()
                    renderPcStatus(lastPcOnline, null)
                    showStatusMessage("Interactive SSH connected ($host).")
                }
                Thread.sleep(250)
                shell.sendLine(command)
            } catch (e: Exception) {
                runOnUi {
                    sshConnected = false
                    btnRunCmd.isEnabled = true
                    appendTerminal("[ssh error] ${e.message ?: e.javaClass.simpleName}\n")
                }
            }
        }
    }

    private fun appendTerminal(text: String) {
        tvTerminalOutput.append(text)
        terminalScroll.post {
            terminalScroll.fullScroll(View.FOCUS_DOWN)
        }
    }

    private fun copyToClipboard(label: String, text: String) {
        if (text.isBlank()) return
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText(label, text))
        toast("$label copied")
    }

    private fun shareText(subject: String, text: String) {
        if (text.isBlank()) return
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_SUBJECT, subject)
            putExtra(Intent.EXTRA_TEXT, text)
        }
        startActivity(Intent.createChooser(send, "Share link"))
    }

    private fun runOnUi(block: () -> Unit) {
        mainHandler.post {
            if (!isFinishing && !isDestroyed) {
                block()
            }
        }
    }

    private fun toast(msg: String) {
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
    }

    private fun formatAgo(seconds: Long): String = when {
        seconds < 60 -> "${seconds}s"
        seconds < 3600 -> "${seconds / 60}m"
        seconds < 86400 -> "${seconds / 3600}h"
        else -> "${seconds / 86400}d"
    }

    companion object {
        private const val REQ_VPN_PERMISSION = 1001
        private const val PI_ONLINE_SEC = 90L
        private const val POLL_NORMAL_MS = 10_000L
        private const val POLL_FAST_MS = 3_000L
        private const val WAKE_TIMEOUT_MS = 60_000L
        private const val CONNECT_WAIT_MS = 180_000L
        private const val VPN_HANDSHAKE_WAIT_MS = 1_500L
    }
}
