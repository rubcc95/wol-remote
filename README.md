# Vegadeo Remote (`wol-remote`)

Wake, manage, and SSH into your home PC over the internet without opening router ports.

```
Client (Web / Android / wolr CLI)
   ├── POST /wake, GET /status, POST /invite ──> Worker (Cloudflare + D1)
   │                                                  ▲
   │                                          GET /seq every 10s
   │                                                  │
   │                                          Raspberry Pi ──Wake on LAN──> PC
   │
   └── Direct SSH (`shutdown -t 0` / terminal) ───────────────────────────> PC (WireGuard 10.10.0.1)
```

## Components

| Client | Location | Capabilities |
| :--- | :--- | :--- |
| **Web App (HTML/CSS/JS)** | [rubcc95.github.io/wol-remote](https://rubcc95.github.io/wol-remote/) | Everyone (including iOS): **Wake**, plus **Invite** / **Admin access** (with SVG QR toggle) for admins. No SSH or shutdown. |
| **Android App (minimal Kotlin)** | Release `latest` (`vegadeo-remote.apk`) | **Wake**, **Invite** / **Admin access** with QR (admins), **Shutdown** over SSH (`shutdown -t 0`), and **built-in SSH terminal**. |
| **`wolr` CLI (Rust)** | Release `latest` (Linux / Windows) | **Wake**, **Shutdown**, **Invite** / **Admin** QR in terminal, **Login**, **SSH setup**, and automatic wake + SSH on bare `wolr`. |
| **Worker API** | Cloudflare Workers + D1 (`worker/`) | CORS-enabled REST endpoints (`/wake`, `/status`, `/seq`, `/invite`, `/redeem`, `/pair/*`, `/logs`). No static UI. |

*(The legacy Rune GUI is preserved in `crates/wol-app/src/ui.rs`.)*

---

## Quick install (`wolr` CLI)

These scripts download the latest prebuilt binary from the `latest` release and add it to your `PATH`:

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

## `wolr` usage

| Command | Description |
| :--- | :--- |
| `wolr` | **All-in-one:** wakes the PC if offline and waits; runs `--conf` if SSH is not configured; then opens `ssh pc-casa`. |
| `wolr --login <code\|url\|key>` | Pairs the device (as **admin** or **guest**). Accepts a raw key, `#invite=...`, `#...`, or `wolremote://pair?...`. |
| `wolr --invite` | *(Admin)* Creates a one-time invite, renders the **QR code in terminal**, and prints both the **web URL** (iOS/browser) and **deep link** (Android). |
| `wolr --admin` | *(Admin)* Prints the **QR code**, **web URL**, and **deep link** with admin access to pair another device. |
| `wolr --wake` | Sends a Wake-on-LAN request (`POST /wake`). |
| `wolr --shutdown` | Powers off the PC directly over SSH (`shutdown -t 0`). |
| `wolr --conf [pairing_code]` | Generates WireGuard/SSH keys, writes `wg0.conf`, `~/.ssh/id_ed25519_vegadeo`, and `Host pc-casa` in `~/.ssh/config`. |
| `wolr --status` | Shows Raspberry Pi, PC, and pairing status. |
| `wolr --help` | Shows help and available aliases. |

---

## Direct downloads (Release `latest`)

- **Android APK (Kotlin):** `https://github.com/rubcc95/wol-remote/releases/download/latest/vegadeo-remote.apk`
- **Linux CLI (`wolr`):** `https://github.com/rubcc95/wol-remote/releases/download/latest/wolr-linux-x86_64`
- **Windows CLI (`wolr.exe`):** `https://github.com/rubcc95/wol-remote/releases/download/latest/wolr-windows-x86_64.exe`

---

## Repository layout

- `crates/wolr/`: lightweight Rust CLI (`wolr`) for Linux and Windows.
- `crates/wol-core/`: shared core library (config, HTTP client, WG/SSH keys, tunnel).
- `crates/wol-app/`: original Rune app (preserved).
- `android/`: minimal Kotlin Android app (Views/XML, ZXing QR, JSch SSH).
- `web/`: static PWA deployed to GitHub Pages.
- `worker/`: Cloudflare Workers REST API + D1 migrations.
- `pi/`: Raspberry Pi Wake-on-LAN polling service and tests.
- `scripts/`: installers (`install.sh`, `install.ps1`, `install.cmd`).
- `tools/`: local ops utilities (`setup.sh`, `image.sh`, `update-pi.sh`, `pc-sync.sh`, etc.).

## Server deployment and maintenance

1. `cd worker && bunx wrangler login` (once, as your normal user).
2. `sudo bash tools/setup.sh [worker-url]`: generates keys in `secrets/`, migrates/deploys the Worker and uploads secrets (as your user), saves `secrets/url`, and configures this PC as a server (as `root`). Use `--limine-only` to refresh Limine after a kernel update.
3. `tools/image.sh`: builds `usb/` for flashing the Raspberry Pi SD card.
4. `tools/update-pi.sh`: updates `pi/wol.py` on a running Raspberry Pi over SSH.

## CI/CD (GitHub Actions)

- **Desktop Releases (`desktop-release.yml`)**: builds `wolr` for Linux and Windows and publishes to `latest` (and `v*` tags).
- **Android APK (`android-apk.yml`)**: builds the minimal Kotlin APK and publishes `vegadeo-remote.apk` to `latest` (and `v*` tags).
- **GitHub Pages (`pages.yml`)**: deploys `web/` to `https://rubcc95.github.io/wol-remote/`.
- **Cloudflare Worker (`worker-deploy.yml`)**: deploys `worker/` on changes or `v*` tags (requires repository secret `CLOUDFLARE_API_TOKEN`).

## Diagnostics & local checks

```bash
ssh -i secrets/pi_ssh pi@wol-pi.local
journalctl -u wol
```

```bash
cargo test -p wolr -p wol-core
cd pi && python3 -m unittest
cd worker && bun run check
```
