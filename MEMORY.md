# MEMORY.md - kraken-mac

Estado actual del proyecto. Solo lo vigente; máximo ~50-60 líneas.

## Estado

- Fases 0-3 cerradas y probadas (2026-12-11): lectura, control, daemon y LCD (dashboard con anillo,
  Luis OK). Plan en `todo.md`, historial en `CHANGELOG.md`.
- **Instalado en el Ryzentosh** como LaunchDaemon: binario en `/Library/PrivilegedHelperTools`
  (enlace en `/usr/local/bin`), config `/etc/kraken-mac.toml`, log `/var/log/kraken-mac.log`.
  Reinicio probado: arranca ~15 s antes del login.
- Reposo/despertar sin probar: el Ryzentosh nunca tuvo un sleep estable y Luis no lo usa. No
  perseguirlo.
- Fase 4: socket de control y app de barra de menús (`app/`, SwiftUI, 11 MB) hechos y probados con
  Luis (2026-12-11); app en /Applications. Publicado: github.com/zreedeecom/kraken-mac (público).
  Queda: login tras reinicio, Developer ID y Homebrew (ver `todo.md`). Las curvas actuales son de
  Luis (zona 50-60 °C más pronunciada a propósito): no tocarlas.

## Hardware y hechos medidos

- Kraken Z73, USB `1e71:3008`, firmware 5.11.0. Ryzen 7 5800X, macOS 15, MacPro7,1 (Hackintosh).
- Temperatura de CPU: clave SMC `TC0P` (sp78) de SMCProcessorAMD. `TG0*` es la GPU.
- Sin host, el firmware sigue su propia curva por líquido: bomba 25-30 %, ventiladores 20 %.
- Al 100 %: bomba ~2575 rpm (silenciosa según Luis), ventiladores ~1750 rpm.
- Carga real (openssl, 16 hilos): CPU ~80 °C, líquido ~30 °C. Ruido "muy tolerable" (Luis).
- `yes > /dev/null` no sirve como prueba de carga: casi todo es tiempo de sistema y la CPU no pasa
  de ~59 °C.
- Consumo del daemon: binario de ~900 KB (con fuentes), ~6 MB de RSS con la LCD, ~0 % de CPU
  (búferes reutilizados y una transferencia por imagen; antes 15-19 MB).
- LCD: memoria de imágenes volátil (no flash, sin desgaste); imágenes por la interfaz USB 0
  (vendor, bulk OUT) con `nusb`; ~90 ms por imagen de 320x320. Brillo 50 % y orientación 270° los
  guarda la Kraken.

## Decisiones vigentes

- Rust sin runtime async, un solo hilo dueño del dispositivo HID. Licencia GPL-3.0-or-later porque
  el protocolo sale de liquidctl/liquidtux (se reimplementa, no se copia).
- Curva escrita en firmware = max(duty por CPU, curva por líquido): si el daemon muere, la Kraken
  sigue reaccionando al líquido. Al parar con SIGTERM se deja la curva base.
- Suelos: bomba 30 %, ventiladores 20 % (los de fábrica). Sensor de CPU caído o emergencia
  (CPU 90 °C, líquido 50 °C): todo al 100 %.
- Si la Kraken informa menos duty del escrito durante 2 ciclos sin escritura entre medias, se
  reescribe (cubre `restore`/`set` manuales y reinicios internos).
- hidapi con `macos-shared-device`: `kraken-mac status` funciona con el daemon en marcha.
- LaunchDaemon (root, desde el arranque) en vez de LaunchAgent. La app habla con él por
  `/var/run/kraken-mac.sock`: lectura libre, cambios solo grupo admin (como antes con sudo).
- Firma: ad-hoc por ahora. Luis quizá se dé de alta en el Apple Developer Program más adelante.
- Repo público: nada de números de serie (las respuestas HID llevan un identificador en los bytes
  2-13; no pegar trazas `--trace` en issues ni docs sin taparlo).

## Trampas activas

- `sudo` no funciona con el prefijo `!` de Claude Code (no hay TTY): Luis lo ejecuta en Terminal.
- launchd abre el log una vez: por eso lo rota el propio daemon (renombra a 1 MB y hace dup2).
- Al parar procesos de prueba: capturar PIDs y matar por PID. En zsh, `kill $pids` con una cadena
  falla; usar un array. `pgrep -f` también encuentra el envoltorio de zsh.
- `/usr/local/{bin,etc}` son de Luis (Homebrew): nada que ejecute o lea el daemon (root) puede vivir
  ahí. Los cambios de código requieren reinstalar: `cargo build --release` y
  `sudo ./target/release/kraken-mac install` (conserva la config).
