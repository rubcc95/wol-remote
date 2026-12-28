const $ = (id) => document.getElementById(id);
const ALMACEN = "clave";
const ESPERA_PI = 60_000;
const PI_CONECTADA = 90;

let enviadaEn = null;
let temporizador;

function hace(s) {
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} días`;
}

async function pedir(ruta, method = "GET") {
  const r = await fetch(ruta, {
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
    ? `PC en línea — modo servidor (hace ${hace(pcVisto)})`
    : `PC sin señal desde hace ${hace(pcVisto)}`;
}

function mostrarResultado(titulo, texto) {
  $("resultado").hidden = false;
  $("resultado-titulo").textContent = titulo;
  $("resultado-texto").value = texto;
  $("btn-copiar").textContent = "Copiar";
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
      $("mensaje").textContent = "PC en línea (modo servidor).";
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

async function encender() {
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

async function crearInvitacion() {
  $("btn-invitar").disabled = true;
  try {
    const { codigo } = await pedir("/invitar", "POST");
    const url = `${location.origin}/#invitar=${codigo}`;
    mostrarResultado("Enlace de un solo uso (solo encender):", url);
  } catch (e) {
    if (e.message !== "clave") $("mensaje").textContent = "No se ha podido crear la invitación.";
  } finally {
    $("btn-invitar").disabled = false;
  }
}

async function crearVincularSsh() {
  $("btn-vincular-ssh").disabled = true;
  try {
    const { codigo } = await pedir("/vincular/crear", "POST");
    const cmd = `curl -fsSL ${location.origin}/vincular.sh | bash -s -- ${codigo}`;
    mostrarResultado("Código de un solo uso (ejecuta en el PC nuevo):", cmd);
  } catch (e) {
    if (e.message !== "clave") $("mensaje").textContent = "No se ha podido generar el código SSH.";
  } finally {
    $("btn-vincular-ssh").disabled = false;
  }
}

/** Espera a que la página se vea de verdad: ni precargada ni en segundo plano. */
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
  const r = await fetch("/canjear", {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ codigo }),
    signal: AbortSignal.timeout(15_000),
  });
  if (r.status === 401 || r.status === 400) {
    mostrar("Este código de vinculación ya se ha usado o no es válido.");
    return false;
  }
  if (!r.ok) {
    mostrar("No se ha podido canjear el código. Prueba otra vez.");
    return false;
  }
  const { clave } = await r.json();
  localStorage.setItem(ALMACEN, clave);
  return true;
}

async function entrar() {
  await visible();
  const pideEncender = location.pathname === "/encender";
  const fragmento = location.hash.slice(1);
  history.replaceState(null, "", "/");

  let recienVinculado = false;
  if (fragmento.startsWith("invitar=")) {
    const codigo = decodeURIComponent(fragmento.slice("invitar=".length));
    if (codigo && (await canjear(codigo))) {
      recienVinculado = true;
    } else if (localStorage.getItem(ALMACEN) === null) {
      return;
    }
  } else if (fragmento) {
    localStorage.setItem(ALMACEN, decodeURIComponent(fragmento));
    recienVinculado = true;
  }

  mostrar();
  if (localStorage.getItem(ALMACEN) === null) return;
  if (pideEncender) return encender();
  if (recienVinculado) $("mensaje").textContent = "Dispositivo vinculado.";
  actualizar();
}

$("encender").addEventListener("click", encender);
$("btn-invitar").addEventListener("click", crearInvitacion);
$("btn-vincular-ssh").addEventListener("click", crearVincularSsh);
$("btn-copiar").addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText($("resultado-texto").value);
    $("btn-copiar").textContent = "Copiado";
  } catch {
    $("resultado-texto").select();
    $("btn-copiar").textContent = "Selecciona y copia";
  }
});
$("vincular").addEventListener("submit", (e) => {
  e.preventDefault();
  localStorage.setItem(ALMACEN, $("clave").value.trim());
  $("clave").value = "";
  mostrar();
  actualizar();
});
document.addEventListener("visibilitychange", actualizar);
window.addEventListener("hashchange", entrar);
entrar();
