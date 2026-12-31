# WireGauge — Guía de instalación, uso y mantenimiento

[← README del proyecto](../README.md) · [Historial de cambios](../CHANGELOG.md)
**Monitor de red nativo para Linux (Tauri 2 + Rust + Python + WebKitGTK).** Observe tráfico del equipo, aplicaciones, conexiones, historial, presupuesto e identidad IP sin consumir tokens ni contratar servicios.

## Instalar en EndeavourOS / Arch / Hyprland

Dependencias oficiales del sistema y herramienta de compilación:

```bash
sudo pacman -S --needed base-devel rust webkit2gtk-4.1 pkgconf openssl curl librsvg python iproute2 iputils nethogs polkit
```

Descarga el repositorio o descomprime el paquete de fuente. Desde la raíz:

```bash
./install.sh --background --capture-support
~/.local/bin/wiregauge open
```

El instalador compila primero el colector y el helper de Rust, y después `desktop/target/release/wiregauge-desktop` y solo sustituye la instalación previa si la compilación tuvo éxito. Crea el launcher **WireGauge** y opcionalmente el servicio systemd de usuario. **No abre Chrome ni ningún navegador externo.** La ventana nativa usa WebKitGTK 4.1, el motor de Tauri en Linux, y el compositor Wayland. El colector Rust calcula muestras y deltas; la API y SQLite permanecen temporalmente en Python, sin privilegios. No usa Electron ni Node en ejecución. Cargo puede descargar dependencias en la primera compilación; el Cargo.lock del colector sí está incluido; el de Tauri todavía no se ha generado porque falta el SDK gráfico. La primera compilación generará ese archivo para futuras compilaciones reproducibles.

Si había una instalación Vigía 0.2 o FlowNet 0.1, se reutiliza su carpeta de datos de usuario, el instalador detiene solo sus servicios/procesos identificados y mueve el launcher antiguo a un respaldo. No elimina tu historial. Para iniciar sin servicio persistente, omite `--background`.

### Medición por aplicación sin terminal

Usa la pestaña **Aplicaciones → Iniciar captura**. Si instalaste con `--capture-support`, el instalador copia un helper Rust fijo, propiedad de root, en `/usr/local/libexec/wiregauge-capture`. Polkit pide autenticación gráfica; solo ese helper ejecuta `/usr/bin/nethogs` con argumentos fijos. No se ejecuta la GUI, la API ni SQLite como root, no se guardan contraseñas y no se otorgan capacidades globales a NetHogs. Cerrar la ventana no detiene el servicio. El botón Detener cierra el pipe y el helper mata y espera al proceso NetHogs. La sesión de captura se detiene si cambia el túnel objetivo; vuelve a autorizar para la nueva interfaz.

En Hyprland necesitas un agente gráfico Polkit activo (por ejemplo `sudo pacman -S --needed hyprpolkitagent`, luego `systemctl --user start hyprpolkitagent`; no instales otro agente si ya tienes uno activo). Si el gestor de servicios de usuario no puede presentar el diálogo de Polkit, detén el servicio y abre WireGauge desde el launcher; este iniciará el servicio local desde la sesión gráfica sin terminal. La alternativa de diagnóstico sigue siendo:

```bash
wiregauge capture
wiregauge capture --interface tun0
```

**Proton/OpenVPN/WireGuard:** cuando hay una VPN activa, el consumo total se mide en la interfaz seleccionada (por defecto la física), mientras que el desglose por aplicación usa el túnel que lleva la ruta de salida. Si hay varios túneles sin ruta inequívoca, selecciona el adecuado explícitamente. Se ignoran interfaces dummy de kill switch. No se suma el tráfico cifrado de Proton con el tráfico interno. Las mediciones históricas por túnel se conservan por separado; no se pueden recuperar bytes anteriores al inicio de captura ni garantizar atribución de todas las conexiones. Los nombres nuevos no guardan argumentos de comando y al consultar/exportar el historial anterior se ocultan dichos argumentos sin borrar cantidades.

### Proton VPN y mapa de países

La pestaña VPN muestra un mapa Natural Earth incorporado, local y sin cuota ni CDN. Selecciona un país, confirma que tu plan permite elegir destinos y pulsa Conectar. El programa llama al cliente oficial `protonvpn connect --country XX`, sin guardar credenciales ni modificar el kill switch. Si tienes el plan gratuito, usa **Conectar al servidor recomendado**; Proton controla el país y los límites de cambio de servidor. No se garantiza una región específica con Free. La app permite verificar la nueva IP explícitamente, pero no finge que un comando exitoso demuestra el país de salida.

Requisitos opcionales en Arch: `sudo pacman -S --needed proton-vpn-cli`, NetworkManager y gnome-keyring. Inicia sesión en el cliente oficial, no en WireGauge. Las configuraciones manuales .ovpn de Proton se detectan y miden igualmente, pero el cambio de país desde WireGauge requiere la CLI oficial; no se migran, leen ni desconectan automáticamente tus perfiles manuales.

## Funciones

- Velocidad RX/TX con gráfica de 30/60/120 segundos, pico y pausa visual (el registro continúa).
- Consumo diario, mensual y desde el inicio de la medición, historial CSV por interfaz y aplicación.
- Captura TCP/UDP con NetHogs, totales por nombre de proceso y búsqueda.
- Adaptadores con IP local, MAC, gateway, velocidad de enlace, errores y descartes, túneles detectados y DNS; prueba ICMP manual hacia la puerta de enlace (3 paquetes).
- Conexiones activas TCP/UDP (`ss`) sin guardar contenido.
- País, ciudad, IP pública e ISP mediante consulta explícita a ipwho.is; geolocalización aproximada y relativa a la ruta de salida/VPN.
- Límite mensual en GB decimales con aviso visual, ajustes persistentes, temas claro/oscuro.
- Ventana nativa redimensionable con Tauri, navegación totalmente local, sin publicidad, telemetría ni IA.

## Arquitectura
`native/`: colector Rust sin dependencias (contadores, deltas y tiempo monotónico), helper fijo de captura; `wiregauge/native.py`: protocolo local por pipes, con tamaño y tiempo límites. `wiregauge/core.py`: detección de interfaz y parser NetHogs, referencia Python para diagnóstico. `store.py`: SQLite y agregación. `monitor.py`: capturas, estado y geolocalización manual. `server.py`: API loopback con token de sesión, Host/Origin y límite de entrada. `desktop/`: Tauri 2, una ventana con navegación limitada a la sesión de localhost, sin comandos IPC ni plugins de ejecución. `static/`: interfaz sin dependencias de frontend en ejecución. Se permite exportar CSV de las dos rutas previstas a la carpeta Descargas con nombres únicos; no se permiten nuevas ventanas ni navegación externa. La URL local nunca se abre en navegador por defecto ni como fallback. El launcher no pasa tokens por argumentos de proceso.

## Limitaciones y privacidad
- Los contadores pertenecen a este equipo, no a todos los dispositivos del router. No sumamos túneles y tarjetas físicas porque duplicaría el tráfico. Puedes seleccionar cada interfaz por separado.
- Solo se mide lo observado desde el arranque del colector. Si se reinicia o se pierde una interfaz, comienza otra base sin retroceder contadores. El presupuesto corresponde a la interfaz elegida.
- NetHogs atribuye TCP/UDP según procesos visibles; tráfico corto o encapsulado puede quedar sin atribuir o asignarse al VPN. Los totales de proceso no tienen por qué coincidir con contadores kernel.
- No se ejecutan pruebas activas de velocidad que consuman datos, no se cambia firewall ni se limita el tráfico automáticamente. El presupuesto muestra avisos; no corta el internet.
- La consulta de IP es opcional y usa HTTPS hacia ipwho.is. No se inspeccionan URLs visitadas ni contenido de paquetes.
- El servicio systemd de usuario dura mientras la sesión lo permita; no se habilita lingering. Para detenerlo: `systemctl --user stop wiregauge.service`.
- Los datos se guardan en `$XDG_DATA_HOME/wiregauge` (por defecto `~/.local/share/wiregauge`); si existía Vigía o FlowNet, se usa su directorio histórico. Conserva esa carpeta al desinstalar.

## Pruebas y validación
```bash
python3 -m unittest discover -s tests -v
node --check wiregauge/static/app.js
node tests/atlas_check.js
cargo test --locked --manifest-path native/Cargo.toml
cargo build --locked --release --manifest-path native/Cargo.toml
cargo test --manifest-path desktop/Cargo.toml
cargo build --release --manifest-path desktop/Cargo.toml
```

Pruebas gráficas opcionales (requiere Playwright y Chromium instalados):

```bash
PYTHONPATH=. python3 tests/browser_check.py
```

El colector Rust fue compilado y ejecutado, y se validó su protocolo contra Linux. Los contratos de captura/VPN se probaron con procesos simulados; no se ejecutó una conexión real de Proton ni captura privilegiada en el laboratorio. En la revisión de documentación posterior a v0.4.0, Chromium verificó las siete vistas, búsqueda, intervalo, ajustes, tema, persistencia y diseño responsive sin excepciones JS. Consultas IP reales, autorización Polkit, GUI Tauri y Wayland reales necesitan probarse en EndeavourOS. No se declara que la ventana Tauri haya sido compilada en el laboratorio cuando el SDK no está instalado.


### Atlas VPN 0.3.1
El mapa de Natural Earth ocupa todo el ancho disponible. Los meridianos y paralelos, los colores claro/oscuro y los marcadores se calculan localmente. El anillo verde representa el **último país verificado por IP**, no un servidor específico ni la ubicación física exacta. El rombo cian y el contorno discontinuo marcan el país seleccionado; ambos pueden coincidir. La selección por teclado se realiza desde el selector de destino. Ninguna selección ejecuta Proton ni consulta tu IP por sí sola.

El actualizador reconoce FlowNet, Vigía o WireGauge aunque el proceso antiguo esté usando una carpeta de datos de otro nombre histórico. Envía SIGTERM únicamente tras comprobar UID, ejecutable Python y módulo/argumentos exactos, y utiliza pidfd para evitar una PID reciclada. Comprueba el bloqueo existente y, si no se libera, aborta sin borrar nada.

## Fuentes técnicas
- [Tauri 2: requisitos](https://v2.tauri.app/start/prerequisites/)
- [Tauri WebviewWindowBuilder](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html)
- [Contadores de Linux](https://docs.kernel.org/networking/statistics.html)
- [Manual de NetHogs](https://man.archlinux.org/man/nethogs.8)
- [Proton CLI](https://protonvpn.com/support/use-linux-cli) y [Arch](https://protonvpn.com/support/linux-vpn-arch)
- [Cambios de servidor Free](https://protonvpn.com/support/change-server-free-plan)
- [Polkit pkexec](https://polkit.pages.freedesktop.org/polkit/pkexec.1.html)
- [Natural Earth, dominio público](https://www.naturalearthdata.com/about/terms-of-use/)
- [ipwho.is](https://ipwhois.io/documentation)

## Desinstalar (sin borrar tus datos)

```bash
systemctl --user disable --now wiregauge.service
rm -f ~/.config/systemd/user/wiregauge.service ~/.local/share/applications/wiregauge.desktop ~/.local/bin/wiregauge
systemctl --user daemon-reload
rm -rf ~/.local/share/wiregauge-app
# Si se instaló el helper opcional:
sudo rm -f /usr/local/libexec/wiregauge-capture
```

Ajusta las rutas si usas XDG_DATA_HOME o XDG_CONFIG_HOME personalizados. La alternativa `wiregauge open --gtk` es explícita, solo si tienes GTK4/WebKitGTK 6.0; tampoco abre un navegador externo.

## Centro de actualizaciones 0.3.2

**Ajustes → Actualizaciones → Buscar actualizaciones** consulta exclusivamente el canal estable de
[RiverFlow96/WireGauge](https://github.com/RiverFlow96/WireGauge).
No hay consulta en segundo plano, telemetría, autenticación GitHub ni consumo de IA.
Una release de código fuente, ZIP histórico o etiqueta de Git no constituye un paquete binario firmado para el actualizador. El canal requiere assets firmados y clave pública provisionada por separado.
Sin publicación válida o clave pública local, el centro se bloquea explícitamente.

El paquete de actualización incluye GUI Tauri, aplicación Python y colector Rust. Descarga solo
tras confirmación, verifica firma Ed25519 sobre el manifiesto, plataforma/versión, tamaño y SHA-256,
y rechaza redirecciones externas, archivos ajenos, duplicados, enlaces y rutas de escape.
Lo guarda separado de las aplicaciones y datos en el directorio XDG `wiregauge-updates/vVERSION`.
No ejecuta scripts de red. Un archivo ya preparado puede aplicarse aunque se cierre la sesión de GUI.

Después de la descarga, cierra la ventana y detén el servicio (si fue instalado con `--background`).
La aplicación se intercambia atómicamente con la copia nueva **solo si no hay bloqueo activo**.
Si el servicio fue abierto manualmente y sigue activo, detenlo antes (el comando falla sin tocar
la instalación en ese caso). Por ejemplo, para una release firmada hipotética v0.4.1:

```bash
systemctl --user stop wiregauge.service
wiregauge update-apply 0.4.1 --confirm
systemctl --user start wiregauge.service
```

El historial SQLite, configuración y helper privilegiado no se sustituyen. La aplicación anterior
queda como `wiregauge-app.rollback` en XDG_DATA_HOME; conserva esa copia. Si falla la nueva versión,
con la ventana cerrada y el servicio detenido:

```bash
wiregauge update-rollback --confirm
systemctl --user start wiregauge.service
```

Rollback intercambia la copia anterior por la actual sin tocar datos. No es una migración de esquema
SQLite; una release futura deberá mantener compatibilidad hacia atrás o documentar una migración
separada. Antes de otra actualización, conserva/mueve la copia previa explícitamente. No se sustituye
el helper root-owned automáticamente; si una versión lo requiere, debe documentar la instalación
manual y solicitar autorización separada.

### Habilitar publicaciones firmadas (mantenedor)
1. Publicar el repositorio y compilar **los dos ejecutables** para cada arquitectura y entorno Linux
compatible. Ejecutar pruebas completas y confirmar compatibilidad de datos y helper.
2. Generar una clave Ed25519 offline, guardarla fuera de GitHub y del repositorio; distribuir la clave
pública por un canal autenticado e independiente, verificando su huella con el propietario.
```bash
openssl genpkey -algorithm ED25519 -out /ruta/privada/wiregauge-signing.pem
openssl pkey -in /ruta/privada/wiregauge-signing.pem -pubout -out wiregauge-update-public.pem
openssl pkey -pubin -in wiregauge-update-public.pem -outform DER | sha256sum
```
3. Cada instalación debe instalar esa clave pública previamente verificada (no descargada del mismo
canal cuya firma valida):
```bash
install -d -m 700 "${XDG_CONFIG_HOME:-$HOME/.config}/wiregauge"
install -m 600 wiregauge-update-public.pem "${XDG_CONFIG_HOME:-$HOME/.config}/wiregauge/update-public.pem"
```
4. Crear los tres assets (ZIP binario, manifiesto JSON, firma SIG) para versión estable **mayor**,
usando los ejecutables construidos para la versión exacta de código:
```bash
python3 tools/build_update_bundle.py \
  --desktop desktop/target/release/wiregauge-desktop \
  --collector native/target/release/wiregauge-collector \
  --key /ruta/privada/wiregauge-signing.pem --output /ruta/releases
```
5. Subir los tres assets a una release estable con etiqueta exacta `vX.Y.Z`. No publicar la clave
privada ni incluir el helper root-owned. Las releases pueden validarse sin acceso a la clave privada.
Si cambia la clave, provisionar la nueva por el mismo canal independiente.

Referencias: [firmas del updater Tauri](https://v2.tauri.app/plugin/updater/),
[GitHub Releases API](https://docs.github.com/en/rest/releases/releases),
[GitHub Release Assets API](https://docs.github.com/en/rest/releases/assets).
Las pruebas offline cubren firmas reales con clave temporal, manipulación, límites, archivo ZIP,
confirmación, aplicación/rollback atómicos en un árbol ficticio y preservación de datos. No se ha
probado una publicación real ni actualización del servicio Tauri en Wayland.

## Personalización 0.4.0

En **Ajustes → Apariencia**, elige tema claro/oscuro y uno de los cuatro acentos
(Radar, Ocean, Iris o Ember). Los colores de IP verificada y destino del mapa no
cambian de significado. Densidad compacta reduce espacio de tarjetas y tablas;
densidad cómoda restaura el espaciado original. El intervalo inicial de gráfica
puede ser 30, 60 o 120 segundos. Un cambio de intervalo durante una sesión se
respeta hasta el siguiente arranque o hasta que cambies el valor predeterminado.

La firma visual de apertura dura menos de un segundo, no captura clics ni impone
espera al colector. Desactívala si prefieres un inicio discreto. La preferencia
«Reducir movimiento» elimina las transiciones y animaciones, igual que una
preferencia de movimiento reducido del sistema para la apertura. La apertura
solo es una decoración de la ventana: no representa una medición ni indica
falsamente que el servicio inicializó.

Se conservan las preferencias en la misma base SQLite de usuario, con valores
predeterminados para instalaciones anteriores. No se modifican datos de tráfico.
Las pruebas de contraste leen los tokens CSS reales: 4,5:1 para texto de
acento, navegación, botón primario y color de gráfica en los ocho pares
tema/acento. La prueba Node valida selección del rango y atributos accesibles.
La vista nativa todavía requiere verificación práctica en Wayland.
