# wol-remote

Enciende un PC de casa desde internet sin abrir puertos en el router.

```
móvil ──POST /wake──> Worker (Cloudflare) <──GET /seq cada 10 s── Raspberry ──Wake on LAN──> PC
```

`/wake` cambia un UUID. Cuando la Raspberry ve que ha cambiado, enciende el PC y lo guarda.
Una orden de hace más de 10 minutos se ignora.

- `worker/`: los endpoints, la página del móvil y la base de datos D1.
- `pi/`: el script de la Raspberry, su servicio y la configuración del primer arranque.
- `windows/`: lo que acompaña a la imagen en el USB. Los pasos están en `LEEME.txt`.
- `config.sh`: la MAC del PC.
- `secretos/` y `usb/`: se generan aquí y no se suben a git.

## Pasos
1. `cd worker && bunx wrangler login`, una sola vez.
2. `tools/desplegar.sh`: genera las claves y publica el Worker.
3. `tools/imagen.sh`: prepara `usb/`.
4. `tools/movil.sh`: muestra el QR con la clave permanente de encendido.
5. `tools/invitar.sh`: genera un QR de un solo uso que vincula un dispositivo de forma permanente sin compartir la clave maestra.

## Si algo falla
La página dice cuándo consultó la Raspberry por última vez. Para entrar en ella desde este PC:

```bash
ssh -i secretos/pi_ssh pi@wol-pi.local
journalctl -u wol
```

Para cambiar las claves, borra `secretos/lectura` y `secretos/encendido` y repite los pasos 2 a 4.

Pruebas: `cd pi && python3 -m unittest` y `cd worker && bun run check`.
