interface Env {
  DB: D1Database;
  /** Used by the Raspberry Pi (/seq) and PC server daemon (/pc/heartbeat, peer sync). */
  READ_KEY?: string;
  /** Master admin key. Grants full access including invites, logs, and pairing. */
  ADMIN_KEY?: string;
  /** Optional: WireGuard server public key (also reported by /pc/heartbeat). */
  WG_SERVER_PUB?: string;
}

interface StateRow {
  seq: string;
  seq_at: number;
  seen_at: number | null;
  ip: string | null;
  ip_at: number | null;
  pc_seen_at: number | null;
  wg_server_pub: string | null;
}

interface PeerRow {
  id: number;
  name: string;
  wg_pub: string;
  ssh_pub: string;
  wg_ip: string;
}

interface DeviceRow {
  hash: string;
  name: string;
  is_admin: number;
}

interface InviteRow {
  hash: string;
  name: string;
  is_admin: number;
}

interface Caller {
  id: string;
  name: string;
  admin: boolean;
}

interface LogRow {
  id: number;
  event: string;
  device_id: string | null;
  device_name: string | null;
  detail: string | null;
  created_at: number;
}

const PC_ONLINE_SECONDS = 60;
const WG_PORT = 51820;
const SSH_USER = "hagans";

const secondsSince = (ms: number) => Math.max(0, Math.round((Date.now() - ms) / 1000));

const CORS_HEADERS: Record<string, string> = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Authorization, Content-Type",
  "Access-Control-Max-Age": "86400",
};

const jsonResponse = (data: unknown, status = 200) =>
  Response.json(data, {
    status,
    headers: { "Cache-Control": "no-store", ...CORS_HEADERS },
  });

const sha256 = (text: string) =>
  crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));

async function sha256Hex(text: string): Promise<string> {
  const bytes = new Uint8Array(await sha256(text));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function generateToken(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function extractBearer(request: Request): string | undefined {
  return request.headers.get("Authorization")?.match(/^Bearer (.+)$/)?.[1];
}

function sanitizeName(raw: unknown, fallback = "device"): string {
  if (typeof raw !== "string") return fallback;
  const cleaned = raw.trim().replace(/[\r\n\t]+/g, " ").slice(0, 48);
  return cleaned || fallback;
}

async function isAuthorizedKey(request: Request, key: string | undefined): Promise<boolean> {
  const token = extractBearer(request);
  if (!key || !token) return false;
  const [a, b] = await Promise.all([sha256(token), sha256(key)]);
  return crypto.subtle.timingSafeEqual(a, b);
}

/** Identifies the caller: master admin key or a paired device stored in D1. */
async function identifyCaller(request: Request, env: Env): Promise<Caller | null> {
  if (await isAuthorizedKey(request, env.ADMIN_KEY)) {
    return { id: "admin", name: "admin", admin: true };
  }
  const token = extractBearer(request);
  if (!token) return null;
  const hash = await sha256Hex(token);
  const row = await env.DB.prepare(
    "SELECT hash, name, is_admin FROM devices WHERE hash = ?",
  )
    .bind(hash)
    .first<DeviceRow>();
  if (!row) return null;
  return {
    id: row.hash.slice(0, 12),
    name: row.name || "device",
    admin: row.is_admin === 1,
  };
}

async function recordLog(
  env: Env,
  event: string,
  deviceId: string | null,
  detail: string | null = null,
): Promise<void> {
  await env.DB.prepare(
    "INSERT INTO logs (event, device_id, detail, created_at) VALUES (?, ?, ?, ?)",
  )
    .bind(event, deviceId, detail, Date.now())
    .run();
}

/** Raspberry Pi endpoint (returns both `age` and `edad` for existing flashed Pi compatibility). */
async function handleReadSeq(request: Request, env: Env): Promise<Response> {
  const now = Date.now();
  const ip = request.headers.get("CF-Connecting-IP")?.trim() || null;
  const row = ip
    ? await env.DB.prepare(
        `UPDATE state
         SET seen_at = ?,
             ip_at = CASE WHEN ip IS NULL OR ip != ? THEN ? ELSE ip_at END,
             ip = ?
         WHERE id = 1
         RETURNING seq, seq_at`,
      )
        .bind(now, ip, now, ip)
        .first<StateRow>()
    : await env.DB.prepare("UPDATE state SET seen_at = ? WHERE id = 1 RETURNING seq, seq_at")
        .bind(now)
        .first<StateRow>();
  if (!row) return jsonResponse({ error: "missing state" }, 500);
  const age = secondsSince(row.seq_at);
  return jsonResponse({ seq: row.seq, age, edad: age });
}

/** PC daemon heartbeat. */
async function handlePcHeartbeat(request: Request, env: Env): Promise<Response> {
  const now = Date.now();
  let wgPub: string | null = null;
  try {
    const body = (await request.json()) as { wg_pub?: unknown };
    if (typeof body?.wg_pub === "string" && /^[A-Za-z0-9+/]{43}=$/.test(body.wg_pub.trim())) {
      wgPub = body.wg_pub.trim();
    }
  } catch {
    // Empty or non-JSON body: only update pc_seen_at.
  }

  const ip = request.headers.get("CF-Connecting-IP")?.trim() || null;
  if (wgPub && ip) {
    await env.DB.prepare(
      `UPDATE state
       SET pc_seen_at = ?,
           wg_server_pub = ?,
           ip_at = CASE WHEN ip IS NULL OR ip != ? THEN ? ELSE ip_at END,
           ip = ?
       WHERE id = 1`,
    )
      .bind(now, wgPub, ip, now, ip)
      .run();
  } else if (wgPub) {
    await env.DB.prepare("UPDATE state SET pc_seen_at = ?, wg_server_pub = ? WHERE id = 1")
      .bind(now, wgPub)
      .run();
  } else {
    await env.DB.prepare("UPDATE state SET pc_seen_at = ? WHERE id = 1").bind(now).run();
  }

  return jsonResponse({ ok: true });
}

async function handleGetIp(env: Env): Promise<Response> {
  const row = await env.DB.prepare("SELECT ip, ip_at FROM state WHERE id = 1").first<StateRow>();
  if (!row) return jsonResponse({ error: "missing state" }, 500);
  return jsonResponse({
    ip: row.ip,
    age: row.ip_at === null ? null : secondsSince(row.ip_at),
  });
}

async function handleWake(env: Env, caller: Caller): Promise<Response> {
  await env.DB.prepare("UPDATE state SET seq = ?, seq_at = ? WHERE id = 1")
    .bind(crypto.randomUUID(), Date.now())
    .run();
  await recordLog(env, "wake", caller.id, null);
  return jsonResponse({ ok: true });
}

async function handleStatus(env: Env, caller: Caller): Promise<Response> {
  const row = await env.DB.prepare(
    "SELECT seq, seq_at, seen_at, pc_seen_at, ip FROM state WHERE id = 1",
  ).first<StateRow>();
  if (!row) return jsonResponse({ error: "missing state" }, 500);
  const pcLastSeen = row.pc_seen_at === null ? null : secondsSince(row.pc_seen_at);
  return jsonResponse({
    seen: row.seen_at === null ? null : secondsSince(row.seen_at),
    picked_up: row.seen_at !== null && row.seen_at > row.seq_at,
    pc_seen: pcLastSeen,
    pc_online: pcLastSeen !== null && pcLastSeen <= PC_ONLINE_SECONDS,
    admin: caller.admin,
    device_id: caller.id,
    name: caller.name,
    ip: caller.admin ? row.ip : null,
  });
}

/** Admin only: creates a one-time invitation code with a device name and role. */
async function handleCreateInvite(request: Request, env: Env, caller: Caller): Promise<Response> {
  let rawName: unknown = undefined;
  let adminFlag = false;
  try {
    const body = (await request.json()) as { name?: unknown; admin?: unknown };
    rawName = body?.name;
    adminFlag = body?.admin === true;
  } catch {
    // Empty body falls back to default name and non-admin role.
  }
  const name = sanitizeName(rawName, "device");
  const code = generateToken();
  const hash = await sha256Hex(code);
  await env.DB.prepare(
    "INSERT INTO invites (hash, name, is_admin, created_at) VALUES (?, ?, ?, ?)",
  )
    .bind(hash, name, adminFlag ? 1 : 0, Date.now())
    .run();
  await recordLog(
    env,
    "invite_created",
    caller.id,
    `for=${name} role=${adminFlag ? "admin" : "device"}`,
  );
  return jsonResponse({ code, name, admin: adminFlag }, 201);
}

/** Public: consumes a one-time invite code and issues a permanent device token. */
async function handleRedeemInvite(request: Request, env: Env): Promise<Response> {
  let code: unknown;
  try {
    ({ code } = (await request.json()) as { code?: unknown });
  } catch {
    return jsonResponse({ error: "invalid request" }, 400);
  }
  if (typeof code !== "string" || !code) {
    return jsonResponse({ error: "invalid code" }, 400);
  }
  const inviteHash = await sha256Hex(code);
  const consumed = await env.DB.prepare(
    "DELETE FROM invites WHERE hash = ? RETURNING hash, name, is_admin",
  )
    .bind(inviteHash)
    .first<InviteRow>();
  if (!consumed) return jsonResponse({ error: "invalid or already used code" }, 401);

  const name = sanitizeName(consumed.name, "device");
  const isAdmin = consumed.is_admin === 1;
  const token = generateToken();
  const tokenHash = await sha256Hex(token);
  await env.DB.prepare(
    "INSERT INTO devices (hash, name, is_admin, created_at) VALUES (?, ?, ?, ?)",
  )
    .bind(tokenHash, name, isAdmin ? 1 : 0, Date.now())
    .run();
  const deviceId = tokenHash.slice(0, 12);
  await recordLog(
    env,
    "invite_redeemed",
    deviceId,
    `role=${isAdmin ? "admin" : "device"}`,
  );
  return jsonResponse({ token, id: deviceId, name, admin: isAdmin });
}

/** Records an SSH connection made by an authorized client. */
async function handleLogSsh(request: Request, env: Env, caller: Caller): Promise<Response> {
  let detail: string | null = null;
  try {
    const body = (await request.json()) as { detail?: unknown };
    if (typeof body?.detail === "string" && body.detail.trim()) {
      detail = body.detail.trim().slice(0, 120);
    }
  } catch {
    // Empty body allowed.
  }
  await recordLog(env, "ssh_connect", caller.id, detail);
  return jsonResponse({ ok: true });
}

/** Admin only: lists recent audit log entries (resolving device_name from devices). */
async function handleGetLogs(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  const rawLimit = Number(url.searchParams.get("limit") ?? "50");
  const limit = Number.isFinite(rawLimit) ? Math.min(Math.max(Math.trunc(rawLimit), 1), 200) : 50;
  const { results } = await env.DB.prepare(
    `SELECT
       l.id,
       l.event,
       l.device_id,
       CASE WHEN l.device_id = 'admin' THEN 'admin' ELSE d.name END AS device_name,
       l.detail,
       l.created_at
     FROM logs l
     LEFT JOIN devices d ON substr(d.hash, 1, 12) = l.device_id
     ORDER BY l.id DESC
     LIMIT ?`,
  )
    .bind(limit)
    .all<LogRow>();
  return jsonResponse({ logs: results ?? [] });
}

/** Admin only: generates a one-time code to register WireGuard + SSH keys. */
async function handleCreatePairingCode(env: Env): Promise<Response> {
  const code = generateToken();
  const hash = await sha256Hex(code);
  await env.DB.prepare("INSERT INTO pairing_codes (hash, created_at) VALUES (?, ?)")
    .bind(hash, Date.now())
    .run();
  return jsonResponse({ code }, 201);
}

async function nextWireGuardIp(env: Env): Promise<string | null> {
  const { results } = await env.DB.prepare("SELECT wg_ip FROM peers").all<{ wg_ip: string }>();
  const used = new Set<string>(["10.10.0.1", "10.10.0.2", "10.10.0.3"]);
  for (const r of results ?? []) used.add(r.wg_ip);
  for (let oct = 4; oct <= 254; oct++) {
    const candidate = `10.10.0.${oct}`;
    if (!used.has(candidate)) return candidate;
  }
  return null;
}

/** Public (protected by one-time pairing code): registers WG + SSH public keys. */
async function handleRedeemPairing(request: Request, env: Env): Promise<Response> {
  let body: { code?: unknown; wg_pub?: unknown; ssh_pub?: unknown; name?: unknown };
  try {
    body = (await request.json()) as typeof body;
  } catch {
    return jsonResponse({ error: "invalid request" }, 400);
  }
  const code = typeof body.code === "string" ? body.code.trim() : "";
  const wgPub = typeof body.wg_pub === "string" ? body.wg_pub.trim() : "";
  const sshPub = typeof body.ssh_pub === "string" ? body.ssh_pub.trim() : "";
  const rawName = typeof body.name === "string" ? body.name.trim() : "client";
  const name = rawName.replace(/[^a-zA-Z0-9._-]/g, "").slice(0, 32) || "client";

  if (!code) return jsonResponse({ error: "missing code" }, 400);
  if (!/^[A-Za-z0-9+/]{43}=$/.test(wgPub)) {
    return jsonResponse({ error: "invalid WireGuard public key" }, 400);
  }
  if (!/^(ssh-ed25519|ecdsa-sha2-nistp256|ssh-rsa) [A-Za-z0-9+/=]+/.test(sshPub)) {
    return jsonResponse({ error: "invalid SSH public key" }, 400);
  }

  const codeHash = await sha256Hex(code);
  const consumed = await env.DB.prepare(
    "DELETE FROM pairing_codes WHERE hash = ? RETURNING hash",
  )
    .bind(codeHash)
    .first();
  if (!consumed) return jsonResponse({ error: "invalid or already used code" }, 401);

  const existing = await env.DB.prepare(
    "SELECT id, wg_ip FROM peers WHERE wg_pub = ?",
  )
    .bind(wgPub)
    .first<{ id: number; wg_ip: string }>();

  let wgIp: string;
  if (existing) {
    wgIp = existing.wg_ip;
    await env.DB.prepare(
      "UPDATE peers SET name = ?, ssh_pub = ?, synced = 0 WHERE id = ?",
    )
      .bind(name, sshPub, existing.id)
      .run();
  } else {
    const nextIp = await nextWireGuardIp(env);
    if (!nextIp) return jsonResponse({ error: "no free IP addresses in 10.10.0.0/24" }, 503);
    wgIp = nextIp;
    await env.DB.prepare(
      "INSERT INTO peers (name, wg_pub, ssh_pub, wg_ip, created_at, synced) VALUES (?, ?, ?, ?, ?, 0)",
    )
      .bind(name, wgPub, sshPub, wgIp, Date.now())
      .run();
  }

  await recordLog(env, "ssh_connect", null, `pair wg+ssh name=${name} wg_ip=${wgIp}`);

  const state = await env.DB.prepare("SELECT ip, wg_server_pub FROM state WHERE id = 1").first<StateRow>();
  return jsonResponse({
    wg_ip: wgIp,
    server_wg_pub: env.WG_SERVER_PUB || state?.wg_server_pub || null,
    endpoint_ip: state?.ip || null,
    endpoint_port: WG_PORT,
    user: SSH_USER,
  });
}

/** PC server daemon: returns peers not yet applied to wg0.conf / authorized_keys. */
async function handlePendingPeers(env: Env): Promise<Response> {
  const { results } = await env.DB.prepare(
    "SELECT id, name, wg_pub, ssh_pub, wg_ip FROM peers WHERE synced = 0 ORDER BY id ASC",
  ).all<PeerRow>();
  return jsonResponse({ peers: results ?? [] });
}

/** PC server daemon: marks applied peers as synced. */
async function handleConfirmPeers(request: Request, env: Env): Promise<Response> {
  let body: { ids?: unknown };
  try {
    body = (await request.json()) as typeof body;
  } catch {
    return jsonResponse({ error: "invalid request" }, 400);
  }
  const ids = Array.isArray(body.ids)
    ? body.ids.filter((x): x is number => typeof x === "number" && Number.isInteger(x) && x > 0)
    : [];
  if (ids.length === 0) return jsonResponse({ ok: true, updated: 0 });

  const stmts = ids.map((id) =>
    env.DB.prepare("UPDATE peers SET synced = 1 WHERE id = ?").bind(id),
  );
  await env.DB.batch(stmts);
  return jsonResponse({ ok: true, updated: ids.length });
}

export default {
  async fetch(request, env) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }
    const { pathname } = new URL(request.url);

    // Raspberry Pi route.
    if (pathname === "/seq") {
      if (request.method !== "GET") return jsonResponse({ error: "method not allowed" }, 405);
      if (!(await isAuthorizedKey(request, env.READ_KEY))) return jsonResponse({ error: "invalid key" }, 401);
      return handleReadSeq(request, env);
    }

    // PC daemon routes.
    if (pathname === "/pc/heartbeat") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      if (!(await isAuthorizedKey(request, env.READ_KEY))) return jsonResponse({ error: "invalid key" }, 401);
      return handlePcHeartbeat(request, env);
    }
    if (pathname === "/pair/pending") {
      if (request.method !== "GET") return jsonResponse({ error: "method not allowed" }, 405);
      if (!(await isAuthorizedKey(request, env.READ_KEY))) return jsonResponse({ error: "invalid key" }, 401);
      return handlePendingPeers(env);
    }
    if (pathname === "/pair/confirm") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      if (!(await isAuthorizedKey(request, env.READ_KEY))) return jsonResponse({ error: "invalid key" }, 401);
      return handleConfirmPeers(request, env);
    }

    // Client API routes.
    if (pathname === "/wake") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller) return jsonResponse({ error: "invalid key" }, 401);
      return handleWake(env, caller);
    }
    if (pathname === "/status") {
      if (request.method !== "GET") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller) return jsonResponse({ error: "invalid key" }, 401);
      return handleStatus(env, caller);
    }
    if (pathname === "/invite") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller || !caller.admin) return jsonResponse({ error: "invalid key" }, 401);
      return handleCreateInvite(request, env, caller);
    }
    if (pathname === "/redeem") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      return handleRedeemInvite(request, env);
    }
    if (pathname === "/logs") {
      if (request.method !== "GET") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller || !caller.admin) return jsonResponse({ error: "invalid key" }, 401);
      return handleGetLogs(request, env);
    }
    if (pathname === "/log/ssh") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller) return jsonResponse({ error: "invalid key" }, 401);
      return handleLogSsh(request, env, caller);
    }
    if (pathname === "/ip") {
      if (request.method !== "GET") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller) return jsonResponse({ error: "invalid key" }, 401);
      return handleGetIp(env);
    }
    if (pathname === "/pair/create") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      const caller = await identifyCaller(request, env);
      if (!caller || !caller.admin) return jsonResponse({ error: "invalid key" }, 401);
      return handleCreatePairingCode(env);
    }
    if (pathname === "/pair/redeem") {
      if (request.method !== "POST") return jsonResponse({ error: "method not allowed" }, 405);
      return handleRedeemPairing(request, env);
    }
    return jsonResponse({ error: "not found" }, 404);
  },
} satisfies ExportedHandler<Env>;
