const $ = (id) => document.getElementById(id);
const STORAGE_KEY = "key";
const PI_WAIT_MS = 60_000;
const PI_ONLINE_SEC = 90;

const DEFAULT_WORKER_URL = "https://wol.rubcc95.workers.dev";
const DEFAULT_WEB_URL = "https://rubcc95.github.io/wol-remote";

const params = new URLSearchParams(location.search);
const WORKER_URL = (params.get("worker") || DEFAULT_WORKER_URL).replace(/\/+$/, "");

let wakeSentAt = null;
let pollTimer;
let qrShowingWeb = true;
let lastDeepLink = "";
let lastWebUrl = "";

function formatAgo(s) {
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

async function apiFetch(path, method = "GET", body = undefined) {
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
  const paired = localStorage.getItem(STORAGE_KEY) !== null;
  $("panel").hidden = !paired;
  $("pair-form").hidden = paired;
  if (!paired) {
    $("admin-actions").hidden = true;
    $("result").hidden = true;
  }
  if (notice) $("pair-text").textContent = notice;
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

function showLinks(deepLink, webUrl, showWeb = true) {
  lastDeepLink = deepLink;
  lastWebUrl = webUrl;
  qrShowingWeb = showWeb;
  $("result").hidden = false;
  $("result-deeplink").value = deepLink;
  $("result-web").value = webUrl;
  $("btn-copy-deeplink").textContent = "Copy deep link";
  $("btn-copy-web").textContent = "Copy web URL";
  renderQr();
}

async function createInvite() {
  $("btn-invite").disabled = true;
  try {
    const { code } = await apiFetch("/invite", "POST");
    const encUrl = encodeURIComponent(WORKER_URL);
    const encCode = encodeURIComponent(code);
    const deepLink = `wolremote://pair?url=${encUrl}&code=${encCode}`;
    const webUrl = `${DEFAULT_WEB_URL}/?worker=${encUrl}#invite=${encCode}`;
    showLinks(deepLink, webUrl, true);
  } catch (e) {
    if (e.message !== "unauthorized") $("message").textContent = "Failed to create invite.";
  } finally {
    $("btn-invite").disabled = false;
  }
}

function showAdminAccess() {
  const token = localStorage.getItem(STORAGE_KEY);
  if (!token) return;
  const encUrl = encodeURIComponent(WORKER_URL);
  const encToken = encodeURIComponent(token);
  const deepLink = `wolremote://pair?url=${encUrl}&code=${encToken}&admin=1`;
  const webUrl = `${DEFAULT_WEB_URL}/?worker=${encUrl}#${encToken}`;
  showLinks(deepLink, webUrl, false);
  $("message").textContent = "Admin access link: do not share it with third parties.";
}

async function copyField(textareaId, buttonId, defaultText) {
  const el = $(textareaId);
  try {
    await navigator.clipboard.writeText(el.value);
    $(buttonId).textContent = "Copied";
    setTimeout(() => ($(buttonId).textContent = defaultText), 2000);
  } catch {
    el.select();
    $(buttonId).textContent = "Select and copy";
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
  const fragment = location.hash.slice(1).trim();
  if (location.hash) {
    history.replaceState(null, "", location.pathname + location.search);
  }

  let justPaired = false;
  if (fragment.startsWith("invite=") || fragment.startsWith("invitar=")) {
    const code = decodeURIComponent(fragment.slice(fragment.indexOf("=") + 1));
    if (code) {
      const res = await redeemCode(code);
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
    }
  } else if (fragment) {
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

$("wake").addEventListener("click", sendWake);
$("btn-invite").addEventListener("click", createInvite);
$("btn-admin-access").addEventListener("click", showAdminAccess);
$("btn-qr-web").addEventListener("click", () => {
  qrShowingWeb = true;
  renderQr();
});
$("btn-qr-deep").addEventListener("click", () => {
  qrShowingWeb = false;
  renderQr();
});
$("btn-copy-deeplink").addEventListener("click", () =>
  copyField("result-deeplink", "btn-copy-deeplink", "Copy deep link"),
);
$("btn-copy-web").addEventListener("click", () =>
  copyField("result-web", "btn-copy-web", "Copy web URL"),
);
$("pair-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const raw = $("key-input").value.trim();
  $("key-input").value = "";
  if (!raw) return;
  const res = await redeemCode(raw);
  if (!res.ok && res.invalid) {
    localStorage.setItem(STORAGE_KEY, raw);
  }
  showView();
  refresh();
});
document.addEventListener("visibilitychange", refresh);
window.addEventListener("hashchange", boot);
boot();
