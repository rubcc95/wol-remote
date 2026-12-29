const $ = (id) => document.getElementById(id);
const STORAGE_KEY = "key";
const WORKER_STORAGE_KEY = "worker_url";
const PI_WAIT_MS = 60_000;
const PI_ONLINE_SEC = 90;

const DEFAULT_WEB_URL = "https://rubcc95.github.io/wol-remote";

function getSavedWorkerUrl() {
  return (localStorage.getItem(WORKER_STORAGE_KEY) || "").replace(/\/+$/, "");
}

function resolveWorkerUrlFromLocation() {
  const params = new URLSearchParams(location.search);
  let fromUrl = params.get("worker") || "";
  if (!fromUrl && location.hash.length > 1) {
    const hashParams = new URLSearchParams(location.hash.slice(1));
    fromUrl = hashParams.get("worker") || "";
  }
  fromUrl = fromUrl.trim().replace(/\/+$/, "");
  if (fromUrl) {
    localStorage.setItem(WORKER_STORAGE_KEY, fromUrl);
    return fromUrl;
  }
  return getSavedWorkerUrl();
}

let WORKER_URL = resolveWorkerUrlFromLocation();

let wakeSentAt = null;
let pollTimer;
let qrShowingWeb = true;
let lastDeepLink = "";
let lastWebUrl = "";
let lastWolrCmd = "";

function formatAgo(s) {
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

async function apiFetch(path, method = "GET", body = undefined) {
  if (!WORKER_URL) {
    showView("Missing ?worker= parameter. Open a full invite or admin link.");
    throw new Error("missing worker url");
  }
  const headers = { Authorization: `Bearer ${localStorage.getItem(STORAGE_KEY)}` };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const r = await fetch(`${WORKER_URL}${path}`, {
    method,
    cache: "no-store",
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(15_000),
  });
  if (r.status === 401) {
    localStorage.removeItem(STORAGE_KEY);
    showView("Invalid key. Please enter it again.");
    throw new Error("unauthorized");
  }
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r.json();
}

function showView(notice) {
  const hasWorker = Boolean(WORKER_URL);
  const paired = hasWorker && localStorage.getItem(STORAGE_KEY) !== null;
  $("panel").hidden = !paired;
  $("no-access").hidden = paired;
  if (!paired) {
    $("admin-actions").hidden = true;
    $("result").hidden = true;
    $("logs-section").hidden = true;
  }
  if (notice) {
    $("pair-text").textContent = notice;
  } else if (!hasWorker) {
    $("pair-text").textContent =
      "Access restricted. Open a full invite or admin link to pair this device.";
  } else {
    $("pair-text").textContent =
      "This device is not paired. Open an invite or admin link.";
  }
}

function renderPi(seen) {
  const online = seen !== null && seen <= PI_ONLINE_SEC;
  $("pi-dot").className = online ? "ok" : "bad";
  $("pi-text").textContent =
    seen === null
      ? "No heartbeat yet"
      : online
        ? `Listening (${formatAgo(seen)} ago)`
        : `Offline (last seen ${formatAgo(seen)} ago)`;
}

function renderPc(pcOnline, pcSeen) {
  if (pcSeen === null || pcSeen === undefined) {
    $("pc-status").hidden = true;
    return;
  }
  $("pc-status").hidden = false;
  $("pc-dot").className = pcOnline ? "ok" : "bad";
  $("pc-text").textContent = pcOnline
    ? `PC online (${formatAgo(pcSeen)} ago)`
    : `PC offline (last seen ${formatAgo(pcSeen)} ago)`;
}

async function refresh() {
  clearTimeout(pollTimer);
  if (document.hidden || localStorage.getItem(STORAGE_KEY) === null) return;
  try {
    const { seen, picked_up: pickedUp, pc_seen: pcSeen, pc_online: pcOnline, admin } =
      await apiFetch("/status");
    renderPi(seen);
    renderPc(pcOnline, pcSeen);
    $("admin-actions").hidden = !admin;

    if (pcOnline && wakeSentAt !== null) {
      wakeSentAt = null;
      $("message").textContent = "PC is online.";
    } else if (wakeSentAt !== null) {
      if (pickedUp) {
        wakeSentAt = null;
        $("message").textContent = "PC is booting.";
      } else if (Date.now() - wakeSentAt > PI_WAIT_MS) {
        $("message").textContent = "Taking longer than usual. Waiting for response…";
      }
    }
  } catch (e) {
    if (e.message === "unauthorized") return;
    $("pi-dot").className = "bad";
    $("pi-text").textContent = "Unable to check status";
  }
  clearTimeout(pollTimer);
  pollTimer = setTimeout(refresh, wakeSentAt === null ? 10_000 : 3_000);
}

async function sendWake() {
  $("wake").disabled = true;
  $("message").textContent = "Sending…";
  try {
    await apiFetch("/wake", "POST");
    wakeSentAt = Date.now();
    $("message").textContent = "Wake order sent. Waiting for response…";
  } catch (e) {
    if (e.message !== "unauthorized") $("message").textContent = "Failed to send. Please try again.";
  } finally {
    $("wake").disabled = false;
  }
  refresh();
}

function renderQr() {
  const target = qrShowingWeb ? lastWebUrl : lastDeepLink;
  if (!target || typeof qrcode !== "function") return;
  try {
    const qr = qrcode(0, "M");
    qr.addData(target);
    qr.make();
    $("qr-wrap").innerHTML = qr.createSvgTag({
      cellSize: 4,
      margin: 8,
      scalable: true,
      alt: { text: qrShowingWeb ? "Web URL QR" : "Android deep link QR" },
    });
  } catch {
    $("qr-wrap").textContent = "Failed to generate QR code.";
  }
  $("btn-qr-web").classList.toggle("active", qrShowingWeb);
  $("btn-qr-web").classList.toggle("inactive", !qrShowingWeb);
  $("btn-qr-deep").classList.toggle("active", !qrShowingWeb);
  $("btn-qr-deep").classList.toggle("inactive", qrShowingWeb);
}

function showLinks(deepLink, webUrl, wolrCmd, showWeb = true) {
  lastDeepLink = deepLink;
  lastWebUrl = webUrl;
  lastWolrCmd = wolrCmd;
  qrShowingWeb = showWeb;
  $("result").hidden = false;
  $("btn-copy-deeplink").textContent = "Copy Android Link";
  $("btn-copy-web").textContent = "Copy Web URL";
  $("btn-copy-wolr").textContent = "Copy wolr command";
  renderQr();
}

async function createInvite(isAdmin = false) {
  const name = $("invite-name").value.trim();
  $("btn-invite").disabled = true;
  $("btn-admin-access").disabled = true;
  try {
    const payload = name ? { name, admin: isAdmin } : { admin: isAdmin };
    const { code } = await apiFetch("/invite", "POST", payload);
    const encUrl = encodeURIComponent(WORKER_URL);
    const encCode = encodeURIComponent(code);
    const deepLink = `wolremote://pair?url=${encUrl}&code=${encCode}`;
    const webUrl = `${DEFAULT_WEB_URL}/#worker=${encUrl}&invite=${encCode}`;
    const wolrCmd = `wolr login ${WORKER_URL} ${code}`;
    showLinks(deepLink, webUrl, wolrCmd, true);
    const label = name ? ` for "${name}"` : "";
    $("message").textContent = isAdmin
      ? `One-time admin invite created${label}.`
      : `One-time invite created${label}.`;
  } catch (e) {
    if (e.message !== "unauthorized") $("message").textContent = "Failed to create invite.";
  } finally {
    $("btn-invite").disabled = false;
    $("btn-admin-access").disabled = false;
  }
}

async function copyText(value, buttonId, defaultText) {
  if (!value) return;
  try {
    await navigator.clipboard.writeText(value);
    $(buttonId).textContent = "Copied";
    setTimeout(() => ($(buttonId).textContent = defaultText), 2000);
  } catch {
    $(buttonId).textContent = "Copy failed";
    setTimeout(() => ($(buttonId).textContent = defaultText), 2000);
  }
}

function waitUntilVisible() {
  return new Promise((resolve) => {
    const check = () => {
      if (document.prerendering || document.visibilityState !== "visible") return;
      document.removeEventListener("visibilitychange", check);
      document.removeEventListener("prerenderingchange", check);
      resolve();
    };
    document.addEventListener("visibilitychange", check);
    document.addEventListener("prerenderingchange", check);
    check();
  });
}

async function redeemCode(code) {
  if (!WORKER_URL) {
    return { ok: false, invalid: false, missingWorker: true };
  }
  const r = await fetch(`${WORKER_URL}/redeem`, {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
    signal: AbortSignal.timeout(15_000),
  });
  if (r.status === 401 || r.status === 400) {
    return { ok: false, invalid: true };
  }
  if (!r.ok) {
    return { ok: false, invalid: false };
  }
  const { token } = await r.json();
  localStorage.setItem(STORAGE_KEY, token);
  return { ok: true };
}

async function boot() {
  await waitUntilVisible();
  WORKER_URL = resolveWorkerUrlFromLocation();
  const fragment = location.hash.slice(1).trim();
  if (location.hash) {
    history.replaceState(null, "", location.pathname + location.search);
  }

  if (!WORKER_URL) {
    showView("Access restricted. Open a full invite or admin link to pair this device.");
    return;
  }

  let justPaired = false;
  const hashParams = new URLSearchParams(fragment);
  const inviteCode = hashParams.get("invite") || hashParams.get("invitar");
  const keyToken = hashParams.get("key") || hashParams.get("token");
  if (inviteCode) {
    const res = await redeemCode(inviteCode);
    if (res.ok) {
      justPaired = true;
    } else if (localStorage.getItem(STORAGE_KEY) === null) {
      showView(
        res.invalid
          ? "This invite code has already been used or is invalid."
          : "Failed to redeem invite code. Please try again.",
      );
      return;
    }
  } else if (keyToken) {
    const res = await redeemCode(keyToken);
    if (res.ok) {
      justPaired = true;
    } else if (res.invalid) {
      localStorage.setItem(STORAGE_KEY, keyToken);
      justPaired = true;
    } else if (localStorage.getItem(STORAGE_KEY) === null) {
      showView("Unable to connect to Worker. Please try again.");
      return;
    }
  } else if (fragment && !hashParams.has("worker")) {
    const raw = decodeURIComponent(fragment);
    const res = await redeemCode(raw);
    if (res.ok) {
      justPaired = true;
    } else if (res.invalid) {
      localStorage.setItem(STORAGE_KEY, raw);
      justPaired = true;
    } else if (localStorage.getItem(STORAGE_KEY) === null) {
      showView("Unable to connect to Worker. Please try again.");
      return;
    }
  }

  showView();
  if (localStorage.getItem(STORAGE_KEY) === null) return;
  if (justPaired) $("message").textContent = "Device paired.";
  refresh();
}

async function loadLogs() {
  const list = $("logs-list");
  $("btn-logs-refresh").disabled = true;
  list.innerHTML = "";
  const loading = document.createElement("div");
  loading.className = "logs-empty";
  loading.textContent = "Loading…";
  list.appendChild(loading);
  try {
    const { logs = [] } = await apiFetch("/logs?limit=50");
    list.innerHTML = "";
    if (logs.length === 0) {
      const empty = document.createElement("div");
      empty.className = "logs-empty";
      empty.textContent = "No logs yet.";
      list.appendChild(empty);
      return;
    }
    for (const entry of logs) {
      const row = document.createElement("div");
      row.className = "log-entry";

      const meta = document.createElement("div");
      meta.className = "log-meta";
      const ev = document.createElement("span");
      ev.className = "log-event";
      ev.textContent = entry.event || "event";
      const ts = document.createElement("span");
      ts.textContent = entry.created_at
        ? new Date(entry.created_at).toLocaleString()
        : "";
      meta.append(ev, ts);

      const detail = document.createElement("div");
      detail.className = "log-detail";
      const actor = entry.device_name || entry.device_id || "—";
      detail.textContent = entry.detail ? `${actor} · ${entry.detail}` : actor;

      row.append(meta, detail);
      list.appendChild(row);
    }
  } catch (e) {
    if (e.message === "unauthorized") return;
    list.innerHTML = "";
    const err = document.createElement("div");
    err.className = "logs-empty";
    err.textContent = "Failed to load logs.";
    list.appendChild(err);
  } finally {
    $("btn-logs-refresh").disabled = false;
  }
}

function toggleLogs() {
  const section = $("logs-section");
  const opening = section.hidden;
  section.hidden = !opening;
  $("btn-logs").textContent = opening ? "Hide logs" : "View logs";
  if (opening) loadLogs();
}

$("wake").addEventListener("click", sendWake);
$("btn-invite").addEventListener("click", () => createInvite(false));
$("btn-admin-access").addEventListener("click", () => createInvite(true));
$("btn-logs").addEventListener("click", toggleLogs);
$("btn-logs-refresh").addEventListener("click", loadLogs);
$("btn-qr-web").addEventListener("click", () => {
  qrShowingWeb = true;
  renderQr();
});
$("btn-qr-deep").addEventListener("click", () => {
  qrShowingWeb = false;
  renderQr();
});
$("btn-copy-deeplink").addEventListener("click", () =>
  copyText(lastDeepLink, "btn-copy-deeplink", "Copy Android Link"),
);
$("btn-copy-web").addEventListener("click", () =>
  copyText(lastWebUrl, "btn-copy-web", "Copy Web URL"),
);
$("btn-copy-wolr").addEventListener("click", () =>
  copyText(lastWolrCmd, "btn-copy-wolr", "Copy wolr command"),
);
document.addEventListener("visibilitychange", refresh);
window.addEventListener("hashchange", boot);
boot();
