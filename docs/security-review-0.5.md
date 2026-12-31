# WireGauge 0.5.0 — revisión de seguridad y estado de validación

**Fecha de revisión:** 31 de diciembre de 2026. Alcance: backend Rust, observación
Linux/Windows, SQLite, API loopback, captura/Proton, actualización, lifecycle
Tauri, source install, dependencias y workflow de empaquetado. La revisión local
no equivale a una auditoría certificada ni garantiza ausencia de vulnerabilidades
futuras. No se consultó una IP pública real, conectó una VPN, ejecutó NetHogs
privilegiado ni instaló una actualización real durante las pruebas.

## Hallazgos y correcciones

| Área | Riesgo revisado | Corrección y evidencia |
| --- | --- | --- |
| Dependencias | Siete avisos RustSec iniciales en SQLite C y ZIP | Actualizados y revalidados los locks; SQLite C 0.41.0, ZIP 9.10.1. Chrono sin mantenimiento sustituido por time 0.3.55 + calendario local nativo. |
| HTTP local | CSRF por Host/Origin, body ambiguo, rutas no autorizadas | Solo IPv4 loopback, token aleatorio de sesión y token de ingesta distinto, Host exacto, Origin exacto si presente, rechazo de cross-site/same-site, JSON con Content-Length único y tope 1 MiB, rechazo de chunked, rutas fijas, CSP sin scripts externos, no CORS. Pruebas de errores 400/403/404/413, Host y longitud duplicados, chunked, token incorrecto, traversal y navegador. |
| Sesión / lock | Enlaces y sustitución de inode, acceso a datos de otro usuario | Directorio privado, ancestros verificados Unix, O_NOFOLLOW/O_NONBLOCK/O_CLOEXEC, UID y tipo regular, nlink e inode antes/después de lock, metadatos de sesión limitados, no URL/token en argumentos. El test intenta dos backends, lock y sesión symlink con destino intacto. |
| SQLite | Symlink/URI, desbordamiento, exposición del historial | SQLite NOFOLLOW sin URI, permisos por descriptor, checks de ownership/inode y WAL/SHM/journal, transacciones acotadas e integrales, SQL parametrizado, deduplicación por nombre sin args, CSV escapa fórmulas. Tests de apertura de esquema 0.4/legacy, sumas desbordadas, privacidad, enlaces y configuración. |
| Métricas | Deltas falsos, doble atribución física/VPN, metadata ausente | Contadores kernel reales, base monotónica, reset/disappearance, una interfaz seleccionada. Linux getifaddrs/procfs/sysfs y RTM_GETROUTE local netlink (sin paquetes). Windows IP Helper API con buffers/accesos acotados, GUID estable, direcciones, metadatos y sockets/PID; nunca se asignan bytes de proceso Windows a partir de sockets. |
| Captura Linux | Ejecución privilegiada o PID arbitraria, proceso huérfano | Helper root-owned fijo, ancestros y binario NetHogs verificados, interfaz validada, pkexec explícito sin shell, cwd raíz/env limpio, stdin EOF y parent-death signal para el hijo propio, parser y lotes acotados, locks por interfaz y cierre al cambiar ruta. Pruebas de comando/parser/delta; Polkit/NetHogs real pendiente de desktop. |
| Comandos y VPN | Inyección / modificación silenciosa de red | Proton Linux solo binario/ruta y modos fijos; código ISO de dos letras y confirmación de plan, timeout y exclusión concurrente. Ping solo gateway observado e interfaz validada (Linux). IP pública, VPN y consulta de releases son manuales. Sin conexión real, credenciales ni cambio de kill switch. |
| Updater fuente Linux | Paquete malicioso, firma falsa, traversal, permisos, rollback | Clave Ed25519 instalada independientemente, manifiesto con firma estricta, HTTPS/redirecciones limitadas sin proxy, SHA-256/tamaño/versión, ZIP de exactamente tres archivos regulares permitidos, límite de descarga/expansión, revalidación antes de aplicar, renameat2 atómico/rollback y locks legacy. Pruebas con clave temporal, firma manipulada, nombres duplicados/traversal/enlaces, key permissions, swap/rollback y sesión activa. Ninguna clave privada real. Windows/AppImage descarga manual y no declaran firma verificada. |
| Tauri / instalación | Navegación a otro origen, shell IPC, backend huérfano, swap parcial | URL loopback validada y navegación fija, ventana emergente denegada, export CSV en rutas exactas, no plugin shell/IPC genérico, sidecar sibling controlado con pipe/EOF y cierre acotado. En Windows sin consola no se exige ConsoleCtrlHandler. Source install usa helper renameat2 de intercambio atómico, conserva locks y rollback auxiliares; tests aislados, no instalación real. |
| GitHub Actions | Pipeline con permisos excesivos, paquete incompleto o hash falso | Acciones fijadas a SHA oficiales, checkout sin credenciales persistentes, lectura por defecto, release job con escritura solo por tag exacto y ambos builds+check de seguridad, assets y sumas verificadas, borrador antes de publicar. No se declara firma Authenticode ni canal automático de confianza. |

## RustSec: resultado reproducible

Se usó `cargo-audit 0.23.0`, base de avisos RustSec commit
`2c08579b19db877c22036ec4984dbabc8351daa2` (base actualizada 2026-12-31).
No se ignoraron avisos. Resultado inicial del lock nativo:

- `RUSTSEC-2026-0459`: libsqlite3-sys 0.36.0 (parche >= 0.39.0).
- `RUSTSEC-2026-0548`, `RUSTSEC-2026-0545`, `RUSTSEC-2026-0367`,
  `RUSTSEC-2026-0369`, `RUSTSEC-2026-0368`, `RUSTSEC-2026-0429`:
  zip 4.6.1 (parches >= 9.0.5 y >= 9.0.0).
- `RUSTSEC-2026-0543`: advertencia de mantenimiento chrono.

Correcciones: rusqlite 0.44.0 con libsqlite3-sys 0.41.0, zip 9.10.1, time 0.3.55.
La nueva ejecución obtuvo **0 vulnerabilidades conocidas y sin avisos de
advertencia** en el lock nativo (167 dependencias) y en el lock Tauri
(374 dependencias). El workflow bloquea la publicación si una auditoría falla.

```bash
cargo audit --file native/Cargo.lock
cargo audit --file desktop/Cargo.lock
```

El estado depende de los locks y de la base de avisos; repetir antes de cada release.

## Evidencia de ejecución local

- 29 pruebas Rust Linux (27 biblioteca + 2 binarios) con backend 0.5.0;
  firma Ed25519 real con claves efímeras, SQLite 0.4 y errores de seguridad.
- Binario Rust ejecutado como proceso real sin privilegios con una base temporal
  legacy FlowNet; API/CSV, mapa, persistencia, llamada no autorizada, bloqueo,
  URL de sesión privada, limpieza al cerrar stdin y rechazo de enlaces
  verificados.
- Chromium real: las siete vistas contra **el backend Rust**, mapa offline,
  ajustes persistentes, tamaño móvil y cero excepciones JavaScript.
- Node atlas/personalización, 6 pruebas dev Python (mapa, contraste y
  migración antigua) y fixture de intercambio atómico de instalación.
- `cargo check --locked --manifest-path native/Cargo.toml --target
  x86_64-pc-windows-gnu --no-default-features --tests`: comprobación cruzada
  de plataforma/sockets Windows con bindings reales; **no ejecución Windows**.
- Fuente Tauri validada por type-check Windows en fixture aislada que sustituye
  solo la generación de contexto y no es ejecutable. Configuración base/overlay
  validada con esquema Tauri oficial 2.13.1. El host Linux no tiene SDK
  WebKitGTK/GTK instalado y no tiene windres MSVC/MinGW; la compilación
  completa de la ventana **no quedó verificada localmente**.

## Puerta de salida

El workflow nativo Ubuntu 22.04 y Windows 2022 debe pasar el RustSec gate,
tests de ambos hosts, compilación real, iniciar backend desde cada paquete
instalado/extractado y verificar artefactos y hashes. El usuario puede hacer
una ejecución manual (no publica) para revisar; los assets de release solo se
publican cuando ambos trabajos y comprobaciones terminan exitosamente.

Límites restantes: el modelo de amenaza no protege frente a un usuario local
comprometido con los mismos permisos, administrador/root o kernel comprometido.
Un proceso local puede causar denegación de servicio; loopback y tokens no son
una frontera contra malware con acceso a archivos del mismo usuario. No se
asegura atribución de bytes por proceso en Windows, ni datos de tráfico previos
a captura, ni compatibilidad con cada adaptador/VPN del mercado. Faltan pruebas
manuales de instalación real, Polkit, Proton autenticado y escritorio Wayland/
Windows, y cualquier canal firmado de producción requiere clave independiente.
