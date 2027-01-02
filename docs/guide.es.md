# WireGauge — Guía en español

[README principal](../README.md) · [Cambios](../CHANGELOG.md) · [Revisión de seguridad](security-review-0.5.md) · [Guía histórica 0.4](legacy-0.4-guide.es.md)

WireGauge ejecuta el backend, servidor, SQLite, colectores y operaciones compatibles en
**Rust**, dentro de una ventana nativa Tauri. La interfaz HTML/CSS/JS permanece local.
No necesitas cuenta, navegador externo, Python, Node ni suscripción para usar la
aplicación instalada.

## Descargar

En [la release 0.8.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0), descarga el AppImage
Linux x86-64 o instalador NSIS Windows x86-64 de la misma versión y su archivo
`SHA256SUMS`. Los binarios se publican únicamente tras compilar y probar ambos
sistemas en sus runners nativos; si solo hay código fuente, la release binaria aún
no está disponible.

Linux:
```bash
sha256sum -c SHA256SUMS --ignore-missing
chmod +x WireGauge-v0.8.0-linux-x86_64.AppImage
./WireGauge-v0.8.0-linux-x86_64.AppImage
```
Si no hay FUSE, prueba `--appimage-extract-and-run`. AppImage no instala el servicio
persistente ni el helper privilegiado.

Windows 10/11 x86-64: verifica el hash con
`Get-FileHash .\WireGauge-v0.8.0-windows-x86_64-setup.exe -Algorithm SHA256`,
compáralo con SHA256SUMS e instala en la cuenta de usuario. WebView2 puede requerir
el bootstrapper oficial de Microsoft. No se declara firma de código Authenticode;
la aparición de una advertencia de reputación depende de Windows. El hash
comprueba integridad, no sustituye una firma autenticada.

## Instalación desde fuente en EndeavourOS/Arch

```bash
sudo pacman -S --needed base-devel rust webkit2gtk-4.1 pkgconf openssl curl librsvg python iproute2 iputils nethogs polkit
./install.sh --background --capture-support
~/.local/bin/wiregauge open
```

Compila antes de sustituir la app. El launcher y servicio instalados llaman al
backend Rust. `--background` instala/activa el servicio de usuario, no una terminal.
En modo sin servicio la ventana crea su backend hijo y lo detiene al salir.
`--capture-support` instala separadamente el helper root-owned de NetHogs; no
eleva la GUI, API o SQLite. Python solo se utiliza para pruebas/herramientas y,
si se detecta un daemon anterior que bloquea la migración, para el helper
opcional de compatibilidad que valida su PID, UID, módulo y liberación del lock.
No forma parte de la aplicación Rust ejecutada.

Si ya tenías FlowNet/Vigía/WireGauge, el instalador conserva su carpeta SQLite y
la aplicación anterior para recuperación. Cierra una instancia previa antes de
instalar. Nunca borres el historial para resolver un bloqueo. Si el servicio
anterior no termina, el instalador falla sin reemplazar los datos.

## Qué se mide y qué no

- Linux: bytes y paquetes por interfaz, contadores de error/descartes, metadatos
  y DNS/gateway, conexiones visibles, historial, CSV, presupuesto y gráfico.
- Windows: mismas mediciones agregadas obtenidas de IP Helper API (interfaces
  identificadas por GUID y alias, metadatos IPv4/IPv6, DNS/gateway, TCP/UDP y
  procesos visibles). Los endpoints remotos UDP pueden ser desconocidos.
- Los bytes **por aplicación** se obtienen mediante NetHogs en Linux cuando
  se autoriza la captura. Windows no dispone de esta atribución en 0.5; se
  muestra explícitamente y no se infiere desde sockets.
- Las interfaces físicas y túneles se contabilizan separadamente.
- Linux dispone de prueba ICMP vinculada a gateway/interfaz. Windows no muestra
  una medición inexistente.
- La consulta opcional IP/país/ISP usa ipwho.is. No se considera ubicación física,
  servidor comprobado ni verificación de conexión.
- El atlas Natural Earth está incorporado. Proton CLI se solicita explícitamente
  en Linux. Inicia sesión en el cliente oficial, no en WireGauge. Solo planes que
  permitan elegir países pueden solicitar un destino; Free usa recomendado.
  En Windows el atlas y la verificación IP siguen disponibles, pero no el control
  de Proton CLI. No se desactiva kill switch ni se modifica firewall.

En Hyprland necesitas un agente gráfico Polkit activo para captura Linux, por
ejemplo `hyprpolkitagent`. Si el sistema no permite diálogo, no ejecutes WireGauge
con sudo; el monitoreo agregado funciona sin captura. Cerrar la ventana de un
servicio persistente no detiene el servicio.

## Prueba de velocidad (0.8.0)

Abre **Velocidad**, elige Ahorro (hasta 2,4 MB de carga útil) o Ampliada (hasta 27,85 MB) e inicia la prueba.
Los valores de descarga y subida son bytes/s decimales: carga útil completada dividida por el tiempo total del
HTTPS. La latencia es la mediana de cinco solicitudes pequeñas tras una de calentamiento, y su variación es la
media de las diferencias absolutas entre muestras consecutivas. No es un ping ICMP ni una prueba multihilo
de velocidad máxima contratada. Las muestras aumentan de tamaño hasta durar lo suficiente o agotar el límite.

Los datos programados son un máximo de carga útil solicitada, no bytes de interfaz efectivamente consumidos;
hay sobrecarga TLS/HTTP y las solicitudes fallidas pueden transferir menos. Se conserva la última medición en
memoria del servicio, sin nuevo almacenamiento persistente. La cancelación se aplica entre solicitudes acotadas;
los resultados parciales quedan disponibles. El servidor es Cloudflare (ve la IP pública de salida), y las subidas
son bytes aleatorios sintéticos. No se cambia la interfaz, VPN ni firewall, y nunca se inicia automáticamente.

## Integración con Waybar / Hyprland

La versión 0.8.0 incluye un módulo de Waybar propio. No es una ventana
flotante y no necesita abrir WireGauge. Puedes incorporarlo a tu barra
existente siguiendo la [guía de Waybar](waybar.md), con un ejemplo JSONC y CSS.
Los valores de velocidad proceden del kernel o del colector ya activo; el
consumo diario aparece únicamente cuando se ha registrado en WireGauge.

## Historial y privacidad

SQLite mantiene el esquema de versiones anteriores. Linux reutiliza
`$XDG_DATA_HOME/wiregauge` o la carpeta legacy `vigia`/`flownet`; Windows usa
`%LOCALAPPDATA%\WireGauge\data`. No se conservan argumentos de comandos, payloads,
URLs visitadas o credenciales. Cualquier secreto de sesión permanece local,
protegido por archivo y token. Los datos se conservan al desinstalar la app
salvo que el usuario decida expresamente eliminar la carpeta de datos.

## Actualización de releases

**Versión 0.8.0:** el nuevo botón calcula y descarga solo archivos o bloques
modificados cuando el release dispone de assets diferenciales firmados y una
clave pública independiente. Consulta [Actualizaciones diferenciales](differential-updates.md)
para el protocolo, bootstrap, confirmación explícita de descarga completa y
publicación segura. La publicación 0.8.0 no contiene assets diferenciales firmados; sus dos instaladores son manuales. Las instrucciones siguientes incluyen la compatibilidad
con el ZIP completo legado.

Ajustes → Actualizaciones consulta manualmente el canal estable de GitHub.

Si tienes la **0.4.0**, el actualizador legado busca exclusivamente un paquete
fuente firmado (manifiesto JSON, firma Ed25519 y ZIP). La release 0.5.0 contiene
AppImage/NSIS y SHA256SUMS; por eso el botón antiguo no la ofrece aunque exista.
Esta transición requiere una única actualización manual desde la release oficial
o el instalador fuente. Cierra la app anterior y, si existe el servicio:
```bash
systemctl --user stop wiregauge.service
```
No elimines SQLite ni los directorios de historial. En la versión 0.8.0 se muestra
la última versión publicada tanto si coincide como si hay una nueva, y se ofrece
descarga manual alternativa cuando no existe paquete fuente firmado. El paquete
fuente sigue exigiendo firma y clave independientemente provisionada.
Windows y AppImage indican el nuevo instalador si existe; el usuario verifica
checksum y actualiza manualmente. No existe ejecución automática de archivos
descargados ni firma de código verificada.

En instalación fuente Linux (`wiregauge-app`), la actualización de paquete
firmado requiere una clave Ed25519 pública provisionada independientemente.
La firma, versión, arquitectura, tamaño, SHA-256, rutas y tipos del ZIP
son verificados. Se conserva el ZIP original para verificar de nuevo antes
de instalar. El paquete solo puede incluir los tres archivos autorizados:
`wiregauge-backend`, `wiregauge-desktop`, `icon.svg`. El helper root-owned y
SQLite nunca se sustituyen.

Tras preparar una actualización válida y cerrar ventana/servicio:
```bash
systemctl --user stop wiregauge.service
wiregauge update-apply 0.5.1 --confirm
systemctl --user start wiregauge.service
```
La versión 0.5.1 es ejemplo hipotético. El intercambio de directorios es atómico;
una copia anterior queda como `wiregauge-app.rollback`. Para restaurarla con
la ventana y servicio detenidos:
```bash
wiregauge update-rollback --confirm
systemctl --user start wiregauge.service
```
Si se mantiene un lock de servicio, la operación se rechaza.

### Mantenedor: publicar actualización fuente firmada

No se distribuye clave privada. Genera y custodia una clave independiente,
distribuye la pública por un canal autenticado distinto del repositorio, y verifica
su huella antes de instalarla en `$XDG_CONFIG_HOME/wiregauge/update-public.pem`
(modo 0600). La release estable debe publicar exactamente manifiesto JSON, firma
raw Ed25519 de 64 bytes y ZIP correspondiente generado por:
```bash
python3 tools/build_update_bundle.py \
  --backend native/target/release/wiregauge-backend \
  --desktop desktop/target/release/wiregauge-desktop \
  --key /ruta/privada/wiregauge-signing.pem --output /ruta/releases
```
Sin clave de confianza independiente y assets firmados, el canal no prepara
actualizaciones fuente. Los binarios Windows/AppImage de CI tienen su propio
canal manual.

## Desinstalación sin borrar datos

Linux AppImage: elimina solo la AppImage. Source install: detén/deshabilita el
servicio, elimina el launcher `~/.local/bin/wiregauge`, entrada de aplicaciones,
unidad de servicio y carpeta de aplicación `wiregauge-app`. Si instalaste
el helper root-owned, retirar `/usr/local/libexec/wiregauge-capture` requiere
autorización explícita. Conserva las carpetas de datos nombradas anteriormente.

Windows: usa Agregar o quitar programas o el desinstalador de WireGauge.
Conserva el directorio de datos si deseas conservar historia.

## Referencias

[Tauri 2](https://v2.tauri.app/start/prerequisites/),
[Windows IP Helper API](https://learn.microsoft.com/windows/win32/iphlp/ip-helper-start-page),
[Linux counters](https://docs.kernel.org/networking/statistics.html),
[NetHogs](https://man.archlinux.org/man/nethogs.8),
[Proton CLI](https://protonvpn.com/support/use-linux-cli),
[Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/) (dominio público).

La revisión de seguridad y verificación de plataforma se mantienen en [security-review-0.5.md](security-review-0.5.md).
