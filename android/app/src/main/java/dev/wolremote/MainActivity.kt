package dev.wolremote

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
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
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Actividad principal nativa en Kotlin puro (Views/XML ligeras, sin Rune UI).
 *
 * Funcionalidades:
 * - Vinculación por deep link (`wolremote://vincular?url=...&codigo=...`), URL web o clave maestra.
 * - Estado en tiempo real de Raspberry Pi y PC + botón Encender (`POST /wake`).
 * - Invitar (solo admin): `POST /invitar`, QR Bitmap real (ZXing) y ambos enlaces con Copiar/Compartir.
 * - Apagar (PC online): ejecuta `shutdown -t 0` directamente por SSH (no pasa por el Worker).
 * - Terminal SSH integrada con JSch + configuración/generación/vinculación de claves SSH.
 */
class MainActivity : Activity() {

    private lateinit var prefs: AppPrefs
    private val mainHandler = Handler(Looper.getMainLooper())
    private val executor: ExecutorService = Executors.newCachedThreadPool()

    // Views — cabecera y secciones
    private lateinit var btnLogout: Button
    private lateinit var sectionLogin: LinearLayout
    private lateinit var sectionPanel: LinearLayout

    // Views — login
    private lateinit var tvLoginMessage: TextView
    private lateinit var etWorkerUrl: EditText
    private lateinit var etLoginInput: EditText
    private lateinit var btnLogin: Button

    // Views — estado y acciones principales
    private lateinit var btnRefresh: Button
    private lateinit var dotPi: View
    private lateinit var tvPiStatus: TextView
    private lateinit var dotPc: View
    private lateinit var tvPcStatus: TextView
    private lateinit var tvStatusMessage: TextView
    private lateinit var btnWake: Button
    private lateinit var btnShutdown: Button

    // Views — admin invitar
    private lateinit var cardAdmin: LinearLayout
    private lateinit var btnCreateInvite: Button
    private lateinit var btnAdminAccess: Button
    private lateinit var layoutInviteResult: LinearLayout
    private lateinit var ivQrCode: ImageView
    private lateinit var btnQrWeb: Button
    private lateinit var btnQrDeep: Button
    private lateinit var tvWebUrl: TextView
    private lateinit var btnCopyWeb: Button
    private lateinit var btnShareWeb: Button
    private lateinit var tvDeepLink: TextView
    private lateinit var btnCopyDeep: Button
    private lateinit var btnShareDeep: Button

    // Views — terminal SSH y config
    private lateinit var btnToggleSshConfig: Button
    private lateinit var layoutSshConfig: LinearLayout
    private lateinit var etSshHost: EditText
    private lateinit var etSshPort: EditText
    private lateinit var etSshUser: EditText
    private lateinit var etSshPrivateKey: EditText
    private lateinit var etSshPublicKey: EditText
    private lateinit var tvSshBindStatus: TextView
    private lateinit var btnGenKey: Button
    private lateinit var btnCopyPubKey: Button
    private lateinit var btnSaveSsh: Button
    private lateinit var btnBindSsh: Button
    private lateinit var btnQuickShutdown: Button
    private lateinit var btnQuickUptime: Button
    private lateinit var btnQuickDf: Button
    private lateinit var btnQuickFree: Button
    private lateinit var terminalScroll: ScrollView
    private lateinit var tvTerminalOutput: TextView
    private lateinit var etCommand: EditText
    private lateinit var btnRunCmd: Button
    private lateinit var btnClearTerm: Button

    // Estado de UI
    private var wakeSentAtMs: Long? = null
    private var inviteWebUrl: String = ""
    private var inviteDeepLink: String = ""
    private var qrShowingWeb: Boolean = true
    private var isResumed: Boolean = false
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
        mainHandler.removeCallbacksAndMessages(null)
        executor.shutdownNow()
        super.onDestroy()
    }

    private fun bindViews() {
        btnLogout = findViewById(R.id.btnLogout)
        sectionLogin = findViewById(R.id.sectionLogin)
        sectionPanel = findViewById(R.id.sectionPanel)

        tvLoginMessage = findViewById(R.id.tvLoginMessage)
        etWorkerUrl = findViewById(R.id.etWorkerUrl)
        etLoginInput = findViewById(R.id.etLoginInput)
        btnLogin = findViewById(R.id.btnLogin)

        btnRefresh = findViewById(R.id.btnRefresh)
        dotPi = findViewById(R.id.dotPi)
        tvPiStatus = findViewById(R.id.tvPiStatus)
        dotPc = findViewById(R.id.dotPc)
        tvPcStatus = findViewById(R.id.tvPcStatus)
        tvStatusMessage = findViewById(R.id.tvStatusMessage)
        btnWake = findViewById(R.id.btnWake)
        btnShutdown = findViewById(R.id.btnShutdown)

        cardAdmin = findViewById(R.id.cardAdmin)
        btnCreateInvite = findViewById(R.id.btnCreateInvite)
        btnAdminAccess = findViewById(R.id.btnAdminAccess)
        layoutInviteResult = findViewById(R.id.layoutInviteResult)
        ivQrCode = findViewById(R.id.ivQrCode)
        btnQrWeb = findViewById(R.id.btnQrWeb)
        btnQrDeep = findViewById(R.id.btnQrDeep)
        tvWebUrl = findViewById(R.id.tvWebUrl)
        btnCopyWeb = findViewById(R.id.btnCopyWeb)
        btnShareWeb = findViewById(R.id.btnShareWeb)
        tvDeepLink = findViewById(R.id.tvDeepLink)
        btnCopyDeep = findViewById(R.id.btnCopyDeep)
        btnShareDeep = findViewById(R.id.btnShareDeep)

        btnToggleSshConfig = findViewById(R.id.btnToggleSshConfig)
        layoutSshConfig = findViewById(R.id.layoutSshConfig)
        etSshHost = findViewById(R.id.etSshHost)
        etSshPort = findViewById(R.id.etSshPort)
        etSshUser = findViewById(R.id.etSshUser)
        etSshPrivateKey = findViewById(R.id.etSshPrivateKey)
        etSshPublicKey = findViewById(R.id.etSshPublicKey)
        tvSshBindStatus = findViewById(R.id.tvSshBindStatus)
        btnGenKey = findViewById(R.id.btnGenKey)
        btnCopyPubKey = findViewById(R.id.btnCopyPubKey)
        btnSaveSsh = findViewById(R.id.btnSaveSsh)
        btnBindSsh = findViewById(R.id.btnBindSsh)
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
        btnLogin.setOnClickListener { submitLogin() }
        etLoginInput.setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE) {
                submitLogin()
                true
            } else {
                false
            }
        }

        btnLogout.setOnClickListener { confirmLogout() }
        btnRefresh.setOnClickListener { refreshStatus() }
        btnWake.setOnClickListener { sendWake() }
        btnShutdown.setOnClickListener { confirmShutdown() }

        btnCreateInvite.setOnClickListener { createInvite() }
        btnAdminAccess.setOnClickListener { showAdminAccess() }
        btnQrWeb.setOnClickListener {
            qrShowingWeb = true
            renderQr()
        }
        btnQrDeep.setOnClickListener {
            qrShowingWeb = false
            renderQr()
        }
        btnCopyWeb.setOnClickListener { copyToClipboard("URL web", inviteWebUrl) }
        btnShareWeb.setOnClickListener { shareText("Invitación Vegadeo Remote (web)", inviteWebUrl) }
        btnCopyDeep.setOnClickListener { copyToClipboard("Deep link Android", inviteDeepLink) }
        btnShareDeep.setOnClickListener { shareText("Invitación Vegadeo Remote (Android)", inviteDeepLink) }

        btnToggleSshConfig.setOnClickListener {
            layoutSshConfig.visibility =
                if (layoutSshConfig.visibility == View.VISIBLE) View.GONE else View.VISIBLE
        }
        btnGenKey.setOnClickListener { generateSshKey() }
        btnCopyPubKey.setOnClickListener {
            val pub = etSshPublicKey.text.toString().trim()
            if (pub.isEmpty()) {
                toast("No hay clave pública todavía")
            } else {
                copyToClipboard("Clave pública SSH", pub)
            }
        }
        btnSaveSsh.setOnClickListener { saveSshFields(showToast = true) }
        btnBindSsh.setOnClickListener { bindSshKeyOnWorker() }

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
        etWorkerUrl.setText(prefs.workerUrl)
        etSshHost.setText(prefs.sshHost)
        etSshPort.setText(prefs.sshPort.toString())
        etSshUser.setText(prefs.sshUser)
        etSshPrivateKey.setText(prefs.sshPrivateKey.orEmpty())
        etSshPublicKey.setText(prefs.sshPublicKey.orEmpty())
        updateSshBindStatusLabel()
    }

    private fun updateSshBindStatusLabel() {
        val hasPriv = !prefs.sshPrivateKey.isNullOrBlank()
        tvSshBindStatus.text = when {
            prefs.sshBound -> "SSH vinculado con el Worker · clave local lista"
            hasPriv -> "Clave SSH guardada localmente (${prefs.sshUser}@${prefs.sshHost}:${prefs.sshPort})"
            else -> "Sin clave SSH configurada"
        }
    }

    private fun renderScreen() {
        val loggedIn = prefs.isLoggedIn()
        sectionLogin.visibility = if (loggedIn) View.GONE else View.VISIBLE
        sectionPanel.visibility = if (loggedIn) View.VISIBLE else View.GONE
        btnLogout.visibility = if (loggedIn) View.VISIBLE else View.GONE
        cardAdmin.visibility = if (loggedIn && prefs.admin) View.VISIBLE else View.GONE
    }

    private fun handleDeepLinkIntent(intent: Intent?) {
        val data = intent?.data ?: return
        if (data.scheme != "wolremote") return
        val parsed = PairingParser.parse(data.toString()) ?: run {
            toast("Enlace de vinculación no válido")
            return
        }
        // Consumir el intent para no re-procesarlo en recreaciones
        intent.data = null
        if (!parsed.workerUrl.isNullOrBlank()) {
            prefs.workerUrl = parsed.workerUrl
            etWorkerUrl.setText(prefs.workerUrl)
        }
        redeemOrUseToken(parsed)
    }

    private fun submitLogin() {
        val workerInput = etWorkerUrl.text.toString().trim()
        val raw = etLoginInput.text.toString().trim()
        if (raw.isEmpty()) {
            tvLoginMessage.text = "Introduce un código, enlace o clave."
            return
        }
        if (workerInput.isNotEmpty()) {
            prefs.workerUrl = workerInput
        }
        val parsed = PairingParser.parse(raw) ?: run {
            tvLoginMessage.text = "No se pudo interpretar el enlace o código."
            return
        }
        if (!parsed.workerUrl.isNullOrBlank()) {
            prefs.workerUrl = parsed.workerUrl
            etWorkerUrl.setText(prefs.workerUrl)
        }
        redeemOrUseToken(parsed)
    }

    private fun redeemOrUseToken(parsed: PairingParser.PairingInput) {
        val workerUrl = prefs.workerUrl
        btnLogin.isEnabled = false
        tvLoginMessage.text = "Vinculando…"

        executor.execute {
            val result = WorkerApi.canjearInvitacion(workerUrl, parsed.codeOrKey)
            runOnUi {
                btnLogin.isEnabled = true
                when (result) {
                    is WorkerApi.CanjeResult.Success -> {
                        prefs.token = result.token
                        prefs.admin = false
                        etLoginInput.setText("")
                        renderScreen()
                        showStatusMessage("Dispositivo vinculado.")
                        refreshStatus()
                    }
                    is WorkerApi.CanjeResult.InvalidCode -> {
                        if (parsed.explicitInvite) {
                            prefs.clearAuth()
                            renderScreen()
                            tvLoginMessage.text = "Este código de invitación ya se ha usado o no es válido."
                        } else {
                            // Puede ser la clave maestra de administrador o una clave permanente existente.
                            prefs.token = parsed.codeOrKey
                            etLoginInput.setText("")
                            renderScreen()
                            refreshStatus()
                        }
                    }
                    is WorkerApi.CanjeResult.NetworkError -> {
                        tvLoginMessage.text = "No se pudo conectar con el Worker: ${result.message}"
                    }
                }
            }
        }
    }

    private fun confirmLogout() {
        AlertDialog.Builder(this)
            .setTitle("Desvincular")
            .setMessage("¿Seguro que quieres borrar la clave guardada en este teléfono?")
            .setPositiveButton("Salir") { _, _ ->
                mainHandler.removeCallbacks(pollRunnable)
                prefs.clearAuth()
                wakeSentAtMs = null
                inviteWebUrl = ""
                inviteDeepLink = ""
                layoutInviteResult.visibility = View.GONE
                tvLoginMessage.text = getString(R.string.login_subtitle)
                renderScreen()
            }
            .setNegativeButton("Cancelar", null)
            .show()
    }

    private fun refreshStatus() {
        mainHandler.removeCallbacks(pollRunnable)
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl

        executor.execute {
            try {
                val estado = WorkerApi.getEstado(workerUrl, token)
                runOnUi {
                    prefs.admin = estado.admin
                    cardAdmin.visibility = if (estado.admin) View.VISIBLE else View.GONE
                    renderPiStatus(estado.visto)
                    renderPcStatus(estado.pcOnline, estado.pcVisto)
                    btnShutdown.visibility = if (estado.pcOnline) View.VISIBLE else View.GONE

                    val sentAt = wakeSentAtMs
                    if (estado.pcOnline && sentAt != null) {
                        wakeSentAtMs = null
                        showStatusMessage("PC en línea.")
                    } else if (sentAt != null) {
                        if (estado.recogida) {
                            wakeSentAtMs = null
                            showStatusMessage("El PC está encendiendo.")
                        } else if (System.currentTimeMillis() - sentAt > WAKE_TIMEOUT_MS) {
                            showStatusMessage("Está tardando más de lo normal. Esperando respuesta…")
                        }
                    }
                    scheduleNextPoll()
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    prefs.clearAuth()
                    wakeSentAtMs = null
                    tvLoginMessage.text = "La clave no es válida. Introdúcela otra vez."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    dotPi.setBackgroundResource(R.drawable.dot_offline)
                    tvPiStatus.text = "No se puede consultar el estado (${e.message ?: "error"})"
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

    private fun renderPiStatus(visto: Long?) {
        val online = visto != null && visto <= PI_ONLINE_SEC
        dotPi.setBackgroundResource(if (online) R.drawable.dot_online else R.drawable.dot_offline)
        tvPiStatus.text = when {
            visto == null -> "Raspberry Pi: aún sin conexión"
            online -> "Raspberry Pi: escuchando (hace ${formatAgo(visto)})"
            else -> "Raspberry Pi: sin conexión desde hace ${formatAgo(visto)}"
        }
    }

    private fun renderPcStatus(pcOnline: Boolean, pcVisto: Long?) {
        dotPc.setBackgroundResource(if (pcOnline) R.drawable.dot_online else R.drawable.dot_offline)
        tvPcStatus.text = when {
            pcVisto == null -> "PC: sin señal registrada"
            pcOnline -> "PC: en línea (hace ${formatAgo(pcVisto)})"
            else -> "PC: sin señal desde hace ${formatAgo(pcVisto)}"
        }
    }

    private fun showStatusMessage(msg: String) {
        tvStatusMessage.text = msg
        tvStatusMessage.visibility = if (msg.isBlank()) View.GONE else View.VISIBLE
    }

    private fun sendWake() {
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl
        btnWake.isEnabled = false
        showStatusMessage("Enviando orden de encendido…")

        executor.execute {
            try {
                WorkerApi.wake(workerUrl, token)
                runOnUi {
                    btnWake.isEnabled = true
                    wakeSentAtMs = System.currentTimeMillis()
                    showStatusMessage("Orden enviada. Esperando respuesta…")
                    refreshStatus()
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    btnWake.isEnabled = true
                    prefs.clearAuth()
                    tvLoginMessage.text = "La clave no es válida. Introdúcela otra vez."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    btnWake.isEnabled = true
                    showStatusMessage("No se pudo enviar: ${e.message ?: "error"}")
                }
            }
        }
    }

    private fun showAdminAccess() {
        val token = prefs.token ?: return
        if (!prefs.admin) {
            toast("Esta acción requiere acceso de administrador")
            return
        }
        val links = PairingParser.buildAdminLinks(token)
        inviteWebUrl = links.webUrl
        inviteDeepLink = links.deepLink
        tvWebUrl.text = inviteWebUrl
        tvDeepLink.text = inviteDeepLink
        layoutInviteResult.visibility = View.VISIBLE
        qrShowingWeb = true
        renderQr()
        toast("QR y enlaces de administrador listos (no los compartas)")
    }

    private fun createInvite() {
        val token = prefs.token ?: return
        val workerUrl = prefs.workerUrl
        btnCreateInvite.isEnabled = false

        executor.execute {
            try {
                val codigo = WorkerApi.crearInvitacion(workerUrl, token)
                val links = PairingParser.buildInviteLinks(workerUrl, codigo)
                runOnUi {
                    btnCreateInvite.isEnabled = true
                    inviteWebUrl = links.webUrl
                    inviteDeepLink = links.deepLink
                    tvWebUrl.text = inviteWebUrl
                    tvDeepLink.text = inviteDeepLink
                    layoutInviteResult.visibility = View.VISIBLE
                    qrShowingWeb = true
                    renderQr()
                }
            } catch (_: WorkerApi.UnauthorizedException) {
                runOnUi {
                    btnCreateInvite.isEnabled = true
                    prefs.clearAuth()
                    tvLoginMessage.text = "La clave de administrador no es válida."
                    renderScreen()
                }
            } catch (e: Exception) {
                runOnUi {
                    btnCreateInvite.isEnabled = true
                    toast("Error al crear invitación: ${e.message ?: "error"}")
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
            toast("No se pudo generar el QR")
        }
        btnQrWeb.alpha = if (qrShowingWeb) 1.0f else 0.55f
        btnQrDeep.alpha = if (qrShowingWeb) 0.55f else 1.0f
    }

    private fun confirmShutdown() {
        saveSshFields(showToast = false)
        if (prefs.sshPrivateKey.isNullOrBlank()) {
            layoutSshConfig.visibility = View.VISIBLE
            toast("Configura o genera una clave SSH primero")
            return
        }
        AlertDialog.Builder(this)
            .setTitle("Apagar PC")
            .setMessage("Se ejecutará 'shutdown -t 0' directamente por SSH en ${prefs.sshUser}@${prefs.sshHost}:${prefs.sshPort}.")
            .setPositiveButton("Apagar") { _, _ -> runSshCommand("shutdown -t 0") }
            .setNegativeButton("Cancelar", null)
            .show()
    }

    private fun saveSshFields(showToast: Boolean) {
        prefs.sshHost = etSshHost.text.toString()
        prefs.sshPort = etSshPort.text.toString().toIntOrNull() ?: AppPrefs.DEFAULT_SSH_PORT
        prefs.sshUser = etSshUser.text.toString()
        prefs.sshPrivateKey = etSshPrivateKey.text.toString()
        prefs.sshPublicKey = etSshPublicKey.text.toString()
        updateSshBindStatusLabel()
        if (showToast) toast("Configuración SSH guardada")
    }

    private fun generateSshKey() {
        btnGenKey.isEnabled = false
        val comment = "vegadeo-${Build.MODEL ?: "android"}".replace(Regex("[^a-zA-Z0-9._-]"), "-")

        executor.execute {
            try {
                val kp = SshClient.generateKeypair(comment)
                runOnUi {
                    btnGenKey.isEnabled = true
                    etSshPrivateKey.setText(kp.privateKeyOpenSsh)
                    etSshPublicKey.setText(kp.publicKeyOpenSsh)
                    prefs.sshBound = false
                    saveSshFields(showToast = false)
                    toast("Clave ${kp.algorithm} generada y guardada")
                }
            } catch (e: Exception) {
                runOnUi {
                    btnGenKey.isEnabled = true
                    toast("Error generando clave: ${e.message ?: "error"}")
                }
            }
        }
    }

    private fun bindSshKeyOnWorker() {
        saveSshFields(showToast = false)
        val token = prefs.token ?: return
        val pub = prefs.sshPublicKey
        if (pub.isNullOrBlank()) {
            toast("Genera o pega una clave pública SSH primero")
            return
        }
        val workerUrl = prefs.workerUrl
        val deviceName = (Build.MODEL ?: "android").replace(Regex("[^a-zA-Z0-9._-]"), "-").take(32)
        btnBindSsh.isEnabled = false

        executor.execute {
            try {
                WorkerApi.vincularSsh(workerUrl, token, pub, deviceName)
                runOnUi {
                    btnBindSsh.isEnabled = true
                    prefs.sshBound = true
                    updateSshBindStatusLabel()
                    toast("Clave SSH vinculada en el Worker")
                }
            } catch (e: Exception) {
                runOnUi {
                    btnBindSsh.isEnabled = true
                    tvSshBindStatus.text = "No se pudo vincular en el Worker: ${e.message ?: "error"}"
                    toast("Error al vincular SSH")
                }
            }
        }
    }

    private fun runSshCommand(command: String) {
        saveSshFields(showToast = false)
        val privKey = prefs.sshPrivateKey
        if (privKey.isNullOrBlank()) {
            layoutSshConfig.visibility = View.VISIBLE
            appendTerminal("\n$ $command\n[error] Falta clave privada SSH. Abre 'Config SSH'.\n")
            return
        }

        val host = prefs.sshHost
        val port = prefs.sshPort
        val user = prefs.sshUser
        val pubKey = prefs.sshPublicKey

        appendTerminal("\n$ $command\n")
        btnRunCmd.isEnabled = false

        executor.execute {
            try {
                val res = SshClient.execCommand(
                    host = host,
                    port = port,
                    user = user,
                    privateKeyOpenSsh = privKey,
                    publicKeyOpenSsh = pubKey,
                    command = command,
                )
                runOnUi {
                    btnRunCmd.isEnabled = true
                    val sb = StringBuilder()
                    if (res.stdout.isNotEmpty()) {
                        sb.append(res.stdout)
                        if (!res.stdout.endsWith("\n")) sb.append('\n')
                    }
                    if (res.stderr.isNotEmpty()) {
                        sb.append("[stderr] ").append(res.stderr)
                        if (!res.stderr.endsWith("\n")) sb.append('\n')
                    }
                    if (res.exitStatus != 0) {
                        sb.append("[exit ").append(res.exitStatus).append("]\n")
                    } else if (res.stdout.isEmpty() && res.stderr.isEmpty()) {
                        sb.append("[ok]\n")
                    }
                    appendTerminal(sb.toString())
                }
            } catch (e: Exception) {
                runOnUi {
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
        toast("$label copiado")
    }

    private fun shareText(subject: String, text: String) {
        if (text.isBlank()) return
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_SUBJECT, subject)
            putExtra(Intent.EXTRA_TEXT, text)
        }
        startActivity(Intent.createChooser(send, "Compartir enlace"))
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
        seconds < 60 -> "$seconds s"
        seconds < 3600 -> "${seconds / 60} min"
        seconds < 86400 -> "${seconds / 3600} h"
        else -> "${seconds / 86400} días"
    }

    companion object {
        private const val PI_ONLINE_SEC = 90L
        private const val POLL_NORMAL_MS = 10_000L
        private const val POLL_FAST_MS = 3_000L
        private const val WAKE_TIMEOUT_MS = 60_000L
    }
}
