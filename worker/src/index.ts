interface Env {
  DB: D1Database;
  /** La usa la Raspberry (y el daemon del PC servidor). Permite /seq, /pc/latido y sync de peers. */
  CLAVE_LECTURA?: string;
  /** Clave maestra del administrador. Permite todo, incluidas invitaciones y vinculación SSH. */
  CLAVE_ENCENDIDO?: string;
  /** Opcional: clave pública WireGuard del servidor (también la reporta /pc/latido). */
  WG_SERVER_PUB?: string;
}

interface Fila {
  seq: string;
  seq_at: number;
  visto_at: number | null;
  ip: string | null;
  ip_at: number | null;
  pc_visto_at: number | null;
  wg_server_pub: string | null;
}

interface PeerRow {
  id: number;
  nombre: string;
  wg_pub: string;
  ssh_pub: string;
  ip_wg: string;
}

const PC_ONLINE_SEGUNDOS = 60;
const PUERTO_WG = 51820;
const USUARIO_SSH = "hagans";

const segundosDesde = (ms: number) => Math.max(0, Math.round((Date.now() - ms) / 1000));

const CORS_HEADERS: Record<string, string> = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Authorization, Content-Type",
  "Access-Control-Max-Age": "86400",
};

const responder = (datos: unknown, status = 200) =>
  Response.json(datos, {
    status,
    headers: { "Cache-Control": "no-store", ...CORS_HEADERS },
  });

const huella = (texto: string) =>
  crypto.subtle.digest("SHA-256", new TextEncoder().encode(texto));

async function huellaHex(texto: string): Promise<string> {
  const bytes = new Uint8Array(await huella(texto));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function generarClave(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  let binario = "";
  for (const b of bytes) binario += String.fromCharCode(b);
  return btoa(binario).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function extraerBearer(request: Request): string | undefined {
  return request.headers.get("Authorization")?.match(/^Bearer (.+)$/)?.[1];
}

async function autorizado(request: Request, clave: string | undefined): Promise<boolean> {
  const recibida = extraerBearer(request);
  // Sin clave configurada no entra nadie.
  if (!clave || !recibida) return false;
  const [a, b] = await Promise.all([huella(recibida), huella(clave)]);
  return crypto.subtle.timingSafeEqual(a, b);
}

/** Acepta la clave maestra o la clave permanente de un dispositivo vinculado. */
async function autorizadoEncendido(request: Request, env: Env): Promise<boolean> {
  if (await autorizado(request, env.CLAVE_ENCENDIDO)) return true;
  const recibida = extraerBearer(request);
  if (!recibida) return false;
  const hash = await huellaHex(recibida);
  const fila = await env.DB.prepare("SELECT 1 FROM dispositivos WHERE hash = ?").bind(hash).first();
  return fila !== null;
}

/** Raspberry: devuelve el seq, apunta que ha consultado y guarda su IP pública si cambia. */
async function leerSeq(request: Request, env: Env): Promise<Response> {
  const ahora = Date.now();
  const ip = request.headers.get("CF-Connecting-IP")?.trim() || null;
  const fila = ip
    ? await env.DB.prepare(
        `UPDATE estado
         SET visto_at = ?,
             ip_at = CASE WHEN ip IS NULL OR ip != ? THEN ? ELSE ip_at END,
             ip = ?
         WHERE id = 1
         RETURNING seq, seq_at`,
      )
        .bind(ahora, ip, ahora, ip)
        .first<Fila>()
    : await env.DB.prepare("UPDATE estado SET visto_at = ? WHERE id = 1 RETURNING seq, seq_at")
        .bind(ahora)
        .first<Fila>();
  if (!fila) return responder({ error: "sin estado" }, 500);
  return responder({ seq: fila.seq, edad: segundosDesde(fila.seq_at) });
}

/** PC servidor (modo multi-user.target): latido de presencia + clave pública WireGuard opcional. */
async function latidoPc(request: Request, env: Env): Promise<Response> {
  const ahora = Date.now();
  let wgPub: string | null = null;
  try {
    const body = (await request.json()) as { wg_pub?: unknown };
    if (typeof body?.wg_pub === "string" && /^[A-Za-z0-9+/]{43}=$/.test(body.wg_pub.trim())) {
      wgPub = body.wg_pub.trim();
    }
  } catch {
    // Cuerpo vacío o no JSON: solo actualiza pc_visto_at.
  }

  const ip = request.headers.get("CF-Connecting-IP")?.trim() || null;
  if (wgPub && ip) {
    await env.DB.prepare(
      `UPDATE estado
       SET pc_visto_at = ?,
           wg_server_pub = ?,
           ip_at = CASE WHEN ip IS NULL OR ip != ? THEN ? ELSE ip_at END,
           ip = ?
       WHERE id = 1`,
    )
      .bind(ahora, wgPub, ip, ahora, ip)
      .run();
  } else if (wgPub) {
    await env.DB.prepare("UPDATE estado SET pc_visto_at = ?, wg_server_pub = ? WHERE id = 1")
      .bind(ahora, wgPub)
      .run();
  } else {
    await env.DB.prepare("UPDATE estado SET pc_visto_at = ? WHERE id = 1").bind(ahora).run();
  }

  return responder({ ok: true });
}

/** Dispositivo autorizado: devuelve la última IP pública vista de casa. */
async function verIp(env: Env): Promise<Response> {
  const fila = await env.DB.prepare("SELECT ip, ip_at FROM estado WHERE id = 1").first<Fila>();
  if (!fila) return responder({ error: "sin estado" }, 500);
  return responder({
    ip: fila.ip,
    edad: fila.ip_at === null ? null : segundosDesde(fila.ip_at),
  });
}

/** Móvil/PC: cambia el seq para que la Raspberry encienda el PC. */
async function encender(env: Env): Promise<Response> {
  await env.DB.prepare("UPDATE estado SET seq = ?, seq_at = ? WHERE id = 1")
    .bind(crypto.randomUUID(), Date.now())
    .run();
  return responder({ ok: true });
}

async function verEstado(request: Request, env: Env): Promise<Response> {
  const fila = await env.DB.prepare(
    "SELECT seq, seq_at, visto_at, pc_visto_at, ip FROM estado WHERE id = 1",
  ).first<Fila>();
  if (!fila) return responder({ error: "sin estado" }, 500);
  const admin = await autorizado(request, env.CLAVE_ENCENDIDO);
  const pcVisto = fila.pc_visto_at === null ? null : segundosDesde(fila.pc_visto_at);
  return responder({
    visto: fila.visto_at === null ? null : segundosDesde(fila.visto_at),
    recogida: fila.visto_at !== null && fila.visto_at > fila.seq_at,
    pc_visto: pcVisto,
    pc_online: pcVisto !== null && pcVisto <= PC_ONLINE_SEGUNDOS,
    admin,
    ip: admin ? fila.ip : null,
  });
}

/** Solo clave maestra: crea un código de vinculación web de un solo uso. */
async function crearInvitacion(env: Env): Promise<Response> {
  const codigo = generarClave();
  const hash = await huellaHex(codigo);
  await env.DB.prepare("INSERT INTO invitaciones (hash, creada_at) VALUES (?, ?)")
    .bind(hash, Date.now())
    .run();
  return responder({ codigo }, 201);
}

/** Público: consume el código de un solo uso y entrega una clave permanente propia. */
async function canjearInvitacion(request: Request, env: Env): Promise<Response> {
  let codigo: unknown;
  try {
    ({ codigo } = (await request.json()) as { codigo?: unknown });
  } catch {
    return responder({ error: "petición no válida" }, 400);
  }
  if (typeof codigo !== "string" || !codigo) {
    return responder({ error: "código no válido" }, 400);
  }
  const hashInv = await huellaHex(codigo);
  const consumida = await env.DB.prepare(
    "DELETE FROM invitaciones WHERE hash = ? RETURNING hash",
  )
    .bind(hashInv)
    .first();
  if (!consumida) return responder({ error: "código no válido o ya usado" }, 401);

  const clave = generarClave();
  const hashClave = await huellaHex(clave);
  await env.DB.prepare("INSERT INTO dispositivos (hash, creado_at) VALUES (?, ?)")
    .bind(hashClave, Date.now())
    .run();
  return responder({ clave });
}

/** Solo clave maestra: genera un código de un solo uso para vincular WireGuard + SSH. */
async function crearCodigoVincular(env: Env): Promise<Response> {
  const codigo = generarClave();
  const hash = await huellaHex(codigo);
  await env.DB.prepare("INSERT INTO vincular_codigos (hash, creada_at) VALUES (?, ?)")
    .bind(hash, Date.now())
    .run();
  return responder({ codigo }, 201);
}

async function siguienteIpWg(env: Env): Promise<string | null> {
  const { results } = await env.DB.prepare("SELECT ip_wg FROM peers").all<{ ip_wg: string }>();
  const usadas = new Set<string>(["10.10.0.1", "10.10.0.2", "10.10.0.3"]);
  for (const r of results ?? []) usadas.add(r.ip_wg);
  for (let oct = 4; oct <= 254; oct++) {
    const candidata = `10.10.0.${oct}`;
    if (!usadas.has(candidata)) return candidata;
  }
  return null;
}

/** Público (protegido por código de un solo uso): registra claves públicas WG + SSH. */
async function canjearVincular(request: Request, env: Env): Promise<Response> {
  let body: { codigo?: unknown; wg_pub?: unknown; ssh_pub?: unknown; nombre?: unknown };
  try {
    body = (await request.json()) as typeof body;
  } catch {
    return responder({ error: "petición no válida" }, 400);
  }
  const codigo = typeof body.codigo === "string" ? body.codigo.trim() : "";
  const wgPub = typeof body.wg_pub === "string" ? body.wg_pub.trim() : "";
  const sshPub = typeof body.ssh_pub === "string" ? body.ssh_pub.trim() : "";
  const nombreRaw = typeof body.nombre === "string" ? body.nombre.trim() : "cliente";
  const nombre = nombreRaw.replace(/[^a-zA-Z0-9._-]/g, "").slice(0, 32) || "cliente";

  if (!codigo) return responder({ error: "falta código" }, 400);
  if (!/^[A-Za-z0-9+/]{43}=$/.test(wgPub)) {
    return responder({ error: "clave pública WireGuard no válida" }, 400);
  }
  if (!/^(ssh-ed25519|ecdsa-sha2-nistp256|ssh-rsa) [A-Za-z0-9+/=]+/.test(sshPub)) {
    return responder({ error: "clave pública SSH no válida" }, 400);
  }

  const hashCod = await huellaHex(codigo);
  const consumido = await env.DB.prepare(
    "DELETE FROM vincular_codigos WHERE hash = ? RETURNING hash",
  )
    .bind(hashCod)
    .first();
  if (!consumido) return responder({ error: "código no válido o ya usado" }, 401);

  const ipWg = await siguienteIpWg(env);
  if (!ipWg) return responder({ error: "sin direcciones IP libres en 10.10.0.0/24" }, 503);

  try {
    await env.DB.prepare(
      "INSERT INTO peers (nombre, wg_pub, ssh_pub, ip_wg, creado_at, sincronizado) VALUES (?, ?, ?, ?, ?, 0)",
    )
      .bind(nombre, wgPub, sshPub, ipWg, Date.now())
      .run();
  } catch {
    return responder({ error: "esta clave WireGuard ya está registrada" }, 409);
  }

  const estado = await env.DB.prepare("SELECT ip, wg_server_pub FROM estado WHERE id = 1").first<Fila>();
  return responder({
    ip_wg: ipWg,
    server_wg_pub: env.WG_SERVER_PUB || estado?.wg_server_pub || null,
    endpoint_ip: estado?.ip || null,
    endpoint_port: PUERTO_WG,
    usuario: USUARIO_SSH,
  });
}

/** PC servidor: recoge peers nuevos aún no aplicados a wg0.conf / authorized_keys. */
async function pendientesVincular(env: Env): Promise<Response> {
  const { results } = await env.DB.prepare(
    "SELECT id, nombre, wg_pub, ssh_pub, ip_wg FROM peers WHERE sincronizado = 0 ORDER BY id ASC",
  ).all<PeerRow>();
  return responder({ peers: results ?? [] });
}

/** PC servidor: marca como sincronizados los peers ya aplicados. */
async function confirmarVincular(request: Request, env: Env): Promise<Response> {
  let body: { ids?: unknown };
  try {
    body = (await request.json()) as typeof body;
  } catch {
    return responder({ error: "petición no válida" }, 400);
  }
  const ids = Array.isArray(body.ids)
    ? body.ids.filter((x): x is number => typeof x === "number" && Number.isInteger(x) && x > 0)
    : [];
  if (ids.length === 0) return responder({ ok: true, actualizados: 0 });

  const stmts = ids.map((id) =>
    env.DB.prepare("UPDATE peers SET sincronizado = 1 WHERE id = ?").bind(id),
  );
  await env.DB.batch(stmts);
  return responder({ ok: true, actualizados: ids.length });
}

export default {
  async fetch(request, env) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }
    const { pathname } = new URL(request.url);
    if (pathname === "/seq") {
      if (request.method !== "GET") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizado(request, env.CLAVE_LECTURA))) return responder({ error: "clave no válida" }, 401);
      return leerSeq(request, env);
    }
    if (pathname === "/pc/latido") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizado(request, env.CLAVE_LECTURA))) return responder({ error: "clave no válida" }, 401);
      return latidoPc(request, env);
    }
    if (pathname === "/wake") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizadoEncendido(request, env))) return responder({ error: "clave no válida" }, 401);
      return encender(env);
    }
    if (pathname === "/estado") {
      if (request.method !== "GET") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizadoEncendido(request, env))) return responder({ error: "clave no válida" }, 401);
      return verEstado(request, env);
    }
    if (pathname === "/invitar") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizado(request, env.CLAVE_ENCENDIDO))) return responder({ error: "clave no válida" }, 401);
      return crearInvitacion(env);
    }
    if (pathname === "/canjear") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      return canjearInvitacion(request, env);
    }
    if (pathname === "/ip") {
      if (request.method !== "GET") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizadoEncendido(request, env))) return responder({ error: "clave no válida" }, 401);
      return verIp(env);
    }
    if (pathname === "/vincular/crear") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizado(request, env.CLAVE_ENCENDIDO))) return responder({ error: "clave no válida" }, 401);
      return crearCodigoVincular(env);
    }
    if (pathname === "/vincular/canjear") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      return canjearVincular(request, env);
    }
    if (pathname === "/vincular/pendientes") {
      if (request.method !== "GET") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizado(request, env.CLAVE_LECTURA))) return responder({ error: "clave no válida" }, 401);
      return pendientesVincular(env);
    }
    if (pathname === "/vincular/confirmar") {
      if (request.method !== "POST") return responder({ error: "método no permitido" }, 405);
      if (!(await autorizado(request, env.CLAVE_LECTURA))) return responder({ error: "clave no válida" }, 401);
      return confirmarVincular(request, env);
    }
    return responder({ error: "no existe" }, 404);
  },
} satisfies ExportedHandler<Env>;
