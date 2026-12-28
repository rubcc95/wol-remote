const $ = (id) => document.getElementById(id);
const ALMACEN = "clave";
const ESPERA_PI = 60_000;
const PI_CONECTADA = 90;

const DEFAULT_WORKER_URL = "https://wol.rubcc95.workers.dev";
const DEFAULT_WEB_URL = "https://rubcc95.github.io/wol-remote";

const params = new URLSearchParams(location.search);
const WORKER_URL = (params.get("worker") || DEFAULT_WORKER_URL).replace(/\/+$/, "");

let enviadaEn = null;
let temporizador;
let qrMostrandoWeb = true;
let ultimoDeepLink = "";
let ultimaWebUrl = "";

function hace(s) {
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} días`;
}

async function pedir(ruta, method = "GET") {
  const r = await fetch(`${WORKER_URL}${ruta}`, {
    method,
    cache: "no-store",
    headers: { Authorization: `Bearer ${localStorage.getItem(ALMACEN)}` },
    signal: AbortSignal.timeout(15_000),
  });
  if (r.status === 401) {
    localStorage.removeItem(ALMACEN);
    mostrar("La clave no es válida. Escríbela otra vez.");
    throw new Error("clave");
  }
  if (!r.ok) throw new Error(`estado ${r.status}`);
  return r.json();
}

function mostrar(aviso) {
  const vinculado = localStorage.getItem(ALMACEN) !== null;
  $("panel").hidden = !vinculado;
  $("vincular").hidden = vinculado;
  if (!vinculado) {
    $("admin-acciones").hidden = true;
    $("resultado").hidden = true;
  }
  if (aviso) $("vincular-texto").textContent = aviso;
}

function pintarPi(visto) {
  const conectada = visto !== null && visto <= PI_CONECTADA;
  $("punto").className = conectada ? "bien" : "mal";
  $("pi-texto").textContent =
    visto === null
      ? "Aún sin conexión"
      : conectada
        ? `Escuchando (hace ${hace(visto)})`
        : `Sin conexión desde hace ${hace(visto)}`;
}

function pintarPc(pcOnline, pcVisto) {
  if (pcVisto === null || pcVisto === undefined) {
    $("pc-estado").hidden = true;
    return;
  }
  $("pc-estado").hidden = false;
  $("pc-punto").className = pcOnline ? "bien" : "mal";
  $("pc-texto").textContent = pcOnline
    ? `PC en línea (hace ${hace(pcVisto)})`
    : `PC sin señal desde hace ${hace(pcVisto)}`;
}

async function actualizar() {
  clearTimeout(temporizador);
  if (document.hidden || localStorage.getItem(ALMACEN) === null) return;
  try {
    const { visto, recogida, pc_visto: pcVisto, pc_online: pcOnline, admin } = await pedir("/estado");
    pintarPi(visto);
    pintarPc(pcOnline, pcVisto);
    $("admin-acciones").hidden = !admin;

    if (pcOnline && enviadaEn !== null) {
      enviadaEn = null;
      $("mensaje").textContent = "PC en línea.";
    } else if (enviadaEn !== null) {
      if (recogida) {
        enviadaEn = null;
        $("mensaje").textContent = "El PC está encendiendo.";
      } else if (Date.now() - enviadaEn > ESPERA_PI) {
        $("mensaje").textContent = "Está tardando más de lo normal. Esperando respuesta…";
      }
    }
  } catch (e) {
    if (e.message === "clave") return;
    $("punto").className = "mal";
    $("pi-texto").textContent = "No se puede consultar el estado";
  }
  clearTimeout(temporizador);
  temporizador = setTimeout(actualizar, enviadaEn === null ? 10_000 : 3_000);
}

async function accionPrincipal() {
  $("encender").disabled = true;
  $("mensaje").textContent = "Enviando…";
  try {
    await pedir("/wake", "POST");
    enviadaEn = Date.now();
    $("mensaje").textContent = "Orden enviada. Esperando respuesta…";
  } catch (e) {
    if (e.message !== "clave") $("mensaje").textContent = "No se ha podido enviar. Prueba otra vez.";
  } finally {
    $("encender").disabled = false;
  }
  actualizar();
}

function pintarQr() {
  const target = qrMostrandoWeb ? ultimaWebUrl : ultimoDeepLink;
  if (!target || typeof qrcode !== "function") return;
  try {
    const qr = qrcode(0, "M");
    qr.addData(target);
    qr.make();
    $("qr-wrap").innerHTML = qr.createSvgTag({
      cellSize: 4,
      margin: 8,
      scalable: true,
      alt: { text: qrMostrandoWeb ? "QR URL web" : "QR deep link Android" },
    });
  } catch {
    $("qr-wrap").textContent = "No se pudo generar el QR.";
  }
  $("btn-qr-web").classList.toggle("activo", qrMostrandoWeb);
  $("btn-qr-web").classList.toggle("inactivo", !qrMostrandoWeb);
  $("btn-qr-deep").classList.toggle("activo", !qrMostrandoWeb);
  $("btn-qr-deep").classList.toggle("inactivo", qrMostrandoWeb);
}

function mostrarEnlaces(deepLink, webUrl, mostrarWeb = true) {
  ultimoDeepLink = deepLink;
  ultimaWebUrl = webUrl;
  qrMostrandoWeb = mostrarWeb;
  $("resultado").hidden = false;
  $("resultado-deeplink").value = deepLink;
  $("resultado-web").value = webUrl;
  $("btn-copiar-deeplink").textContent = "Copiar deep link";
  $("btn-copiar-web").textContent = "Copiar URL web";
  pintarQr();
}

async function crearInvitacion() {
  $("btn-invitar").disabled = true;
  try {
    const { codigo } = await pedir("/invitar", "POST");
    const deepLink = `wolremote://vincular?codigo=${encodeURIComponent(codigo)}`;
    const webUrl = `${DEFAULT_WEB_URL}/#invitar=${encodeURIComponent(codigo)}`;
    mostrarEnlaces(deepLink, webUrl, true);
  } catch (e) {
    if (e.message !== "clave") $("mensaje").textContent = "No se ha podido crear la invitación.";
  } finally {
    $("btn-invitar").disabled = false;
  }
}

function mostrarAccesoAdmin() {
  const token = localStorage.getItem(ALMACEN);
  if (!token) return;
  const deepLink = `wolremote://vincular?codigo=${encodeURIComponent(token)}&admin=1`;
  const webUrl = `${DEFAULT_WEB_URL}/#${encodeURIComponent(token)}`;
  mostrarEnlaces(deepLink, webUrl, false);
  $("mensaje").textContent = "Enlace con acceso de administrador: no lo compartas con terceros.";
}

async function copiarCampo(textareaId, buttonId, defaultText) {
  const el = $(textareaId);
  try {
    await navigator.clipboard.writeText(el.value);
    $(buttonId).textContent = "Copiado";
    setTimeout(() => ($(buttonId).textContent = defaultText), 2000);
  } catch {
    el.select();
    $(buttonId).textContent = "Selecciona y copia";
  }
}

function visible() {
  return new Promise((listo) => {
    const mirar = () => {
      if (document.prerendering || document.visibilityState !== "visible") return;
      document.removeEventListener("visibilitychange", mirar);
      document.removeEventListener("prerenderingchange", mirar);
      listo();
    };
    document.addEventListener("visibilitychange", mirar);
    document.addEventListener("prerenderingchange", mirar);
    mirar();
  });
}

async function canjear(codigo) {
  const r = await fetch(`${WORKER_URL}/canjear`, {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ codigo }),
    signal: AbortSignal.timeout(15_000),
  });
  if (r.status === 401 || r.status === 400) {
    return { ok: false, invalido: true };
  }
  if (!r.ok) {
    return { ok: false, invalido: false };
  }
  const { clave } = await r.json();
  localStorage.setItem(ALMACEN, clave);
  return { ok: true };
}

async function entrar() {
  await visible();
  const fragmento = location.hash.slice(1).trim();
  if (location.hash) {
    history.replaceState(null, "", location.pathname + location.search);
  }

  let recienVinculado = false;
  if (fragmento.startsWith("invitar=") || fragmento.startsWith("invite=")) {
    const codigo = decodeURIComponent(fragmento.slice(fragmento.indexOf("=") + 1));
    if (codigo) {
      const res = await canjear(codigo);
      if (res.ok) {
        recienVinculado = true;
      } else if (localStorage.getItem(ALMACEN) === null) {
        mostrar(
          res.invalido
            ? "Este código de vinculación ya se ha usado o no es válido."
            : "No se ha podido canjear el código. Prueba otra vez.",
        );
        return;
      }
    }
  } else if (fragmento) {
    const raw = decodeURIComponent(fragmento);
    const res = await canjear(raw);
    if (res.ok) {
      recienVinculado = true;
    } else if (res.invalido) {
      localStorage.setItem(ALMACEN, raw);
      recienVinculado = true;
    } else if (localStorage.getItem(ALMACEN) === null) {
      mostrar("No se ha podido conectar con el Worker. Prueba otra vez.");
      return;
    }
  }

  mostrar();
  if (localStorage.getItem(ALMACEN) === null) return;
  if (recienVinculado) $("mensaje").textContent = "Dispositivo vinculado.";
  actualizar();
}

$("encender").addEventListener("click", accionPrincipal);
$("btn-invitar").addEventListener("click", crearInvitacion);
$("btn-admin-acceso").addEventListener("click", mostrarAccesoAdmin);
$("btn-qr-web").addEventListener("click", () => {
  qrMostrandoWeb = true;
  pintarQr();
});
$("btn-qr-deep").addEventListener("click", () => {
  qrMostrandoWeb = false;
  pintarQr();
});
$("btn-copiar-deeplink").addEventListener("click", () =>
  copiarCampo("resultado-deeplink", "btn-copiar-deeplink", "Copiar deep link"),
);
$("btn-copiar-web").addEventListener("click", () =>
  copiarCampo("resultado-web", "btn-copiar-web", "Copiar URL web"),
);
$("vincular").addEventListener("submit", async (e) => {
  e.preventDefault();
  const raw = $("clave").value.trim();
  $("clave").value = "";
  if (!raw) return;
  const res = await canjear(raw);
  if (!res.ok && res.invalido) {
    localStorage.setItem(ALMACEN, raw);
  }
  mostrar();
  actualizar();
});
document.addEventListener("visibilitychange", actualizar);
window.addEventListener("hashchange", entrar);
entrar();
