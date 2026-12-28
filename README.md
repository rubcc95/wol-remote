# Vegadeo Remote (`wol-remote`)

Enciende, administra y accede por SSH a tu PC de casa desde internet sin abrir puertos en el router.

```
Cliente (Web / Android / wolr CLI)
   ├── POST /wake, GET /estado, POST /invitar ──> Worker (Cloudflare + D1)
   │                                                  ▲
   │                                          GET /seq cada 10 s
   │                                                  │
   │                                          Raspberry Pi ──Wake on LAN──> PC
   │
   └── SSH directo (apagar con `shutdown -t 0` / terminal) ───────────────> PC (WireGuard 10.10.0.1)
```

## Componentes

| Cliente | Dónde | Qué permite |
| :--- | :--- | :--- |
| **Web App (HTML/CSS/JS)** | [rubcc95.github.io/wol-remote](https://rubcc95.github.io/wol-remote/) | Para todos (incluido iOS): **Encender** y, si eres admin, **Invitar**. Sin SSH ni apagado. |
| **App Android (Kotlin mínima)** | Release `latest` (`vegadeo-remote.apk`) | **Encender**, **Invitar** con QR (admins), **Apagar** por SSH (`shutdown -t 0`) y **terminal SSH integrada**. |
| **CLI `wolr` (Rust)** | Release `latest` (Linux / Windows) | **Encender**, **Invitar** con QR en terminal, **Login**, **Configurar SSH**, y arranque + conexión SSH automática al ejecutar `wolr` sin argumentos. |
| **Worker API** | Cloudflare Workers + D1 (`worker/`) | Endpoints REST con CORS (`/wake`, `/estado`, `/seq`, `/invitar`, `/canjear`, `/vincular/*`). Sin interfaz web. |

*(La antigua interfaz gráfica en Rune se conserva en `crates/wol-app/src/ui.rs`.)*

---

## Instalación rápida de la CLI (`wolr`)

Los scripts descargan el último binario compilado desde la release `latest` y lo añaden al `PATH`:

### Linux (Bash)
```bash
curl -fsSL https://raw.githubusercontent.com/rubcc95/wol-remote/main/scripts/install.sh | bash
```

### Windows (PowerShell)
```powershell
irm https://raw.githubusercontent.com/rubcc95/wol-remote/main/scripts/install.ps1 | iex
```

### Windows (CMD)
```cmd
curl -fsSL https://raw.githubusercontent.com/rubcc95/wol-remote/main/scripts/install.cmd -o "%TEMP%\wolr-install.cmd" && "%TEMP%\wolr-install.cmd"
```

---

## Uso de `wolr`

| Comando | Descripción |
| :--- | :--- |
| `wolr` | **Todo en uno:** si el PC está apagado lo enciende y espera; si falta configurar SSH ejecuta `--conf`; y abre `ssh pc-casa` directamente. |
| `wolr --login <codigo\|url\|clave>` | Vincula el dispositivo (como **admin** o como **invitado**). Acepta clave directa, `#invitar=...`, `#...` o `wolremote://vincular?...`. |
| `wolr --invite` | *(Admin)* Crea una invitación de un solo uso, muestra el **QR en la terminal** e imprime tanto la **URL web** (iOS/navegador) como el **deep link** (Android). |
| `wolr --admin` | *(Admin)* Muestra el **QR**, la **URL web** y el **deep link** con acceso de administrador para vincular otro dispositivo propio. |
| `wolr --wake` | Envía la orden de encendido Wake-on-LAN (`POST /wake`). |
| `wolr --shutdown` | Apaga el PC directamente por SSH (`shutdown -t 0`). |
| `wolr --conf [codigo_vincular]` | Prepara las claves WireGuard/SSH, `wg0.conf`, `~/.ssh/id_ed25519_vegadeo` y `Host pc-casa` en `~/.ssh/config`. |
| `wolr --status` | Muestra el estado de la Raspberry, del PC y de tu vinculación. |
| `wolr --help` | Muestra la ayuda y alias disponibles. |

---

## Descargas directas (Release `latest`)

- **Android APK (Kotlin):** `https://github.com/rubcc95/wol-remote/releases/download/latest/vegadeo-remote.apk`
- **Linux CLI (`wolr`):** `https://github.com/rubcc95/wol-remote/releases/download/latest/wolr-linux-x86_64`
- **Windows CLI (`wolr.exe`):** `https://github.com/rubcc95/wol-remote/releases/download/latest/wolr-windows-x86_64.exe`

---

## Estructura del repositorio

- `crates/wolr/`: CLI ligera `wolr` en Rust (Linux y Windows).
- `crates/wol-core/`: lógica compartida (configuración, cliente HTTP, claves WG/SSH, túnel).
- `crates/wol-app/`: app Rune original (conservada).
- `android/`: app Android mínima en Kotlin (Views/XML, ZXing QR, JSch SSH).
- `web/`: PWA estática publicada en GitHub Pages.
- `worker/`: API de endpoints en Cloudflare Workers + migraciones D1.
- `pi/`: servicio y scripts de la Raspberry Pi (Wake on LAN).
- `scripts/`: instaladores `install.sh`, `install.ps1` e `install.cmd`.
- `tools/`: utilidades locales (`desplegar.sh`, `imagen.sh`, `invitar.sh`, `pc-sync.py`, etc.).

## Despliegue y mantenimiento del servidor

1. `cd worker && bunx wrangler login` (una sola vez).
2. `tools/desplegar.sh`: genera claves y publica el Worker.
3. `tools/imagen.sh`: prepara `usb/` para la Raspberry Pi.
4. `tools/invitar.sh`: genera un QR de un solo uso desde `secretos/` apuntando a `https://rubcc95.github.io/wol-remote/#invitar=...` (y muestra el deep link de Android).

## CI/CD (GitHub Actions)

- **Desktop Releases (`desktop-release.yml`)**: compila `wolr` para Linux y Windows y publica en `latest` (y en tags `v*`).
- **Android APK (`android-apk.yml`)**: compila la APK mínima en Kotlin y publica `vegadeo-remote.apk` en `latest` (y en tags `v*`).
- **GitHub Pages (`pages.yml`)**: publica `web/` en `https://rubcc95.github.io/wol-remote/`.
- **Cloudflare Worker (`worker-deploy.yml`)**: despliega `worker/` al subir cambios o un tag `v*` (requiere el secreto `CLOUDFLARE_API_TOKEN` en el repositorio).

## Diagnóstico

```bash
ssh -i secretos/pi_ssh pi@wol-pi.local
journalctl -u wol
```

Pruebas locales:
```bash
cargo test -p wolr -p wol-core
cd pi && python3 -m unittest
cd worker && bun run check
```
