# Vigía
**Monitor de red nativo para Linux (Tauri 2 + Python + WebKitGTK).** Observe tráfico del equipo, aplicaciones, conexiones, historial, presupuesto e identidad IP sin consumir tokens ni contratar servicios.

## Instalar en EndeavourOS / Arch / Hyprland

Dependencias oficiales del sistema y herramienta de compilación:

```bash
sudo pacman -S --needed base-devel rust webkit2gtk-4.1 pkgconf openssl curl librsvg python iproute2 iputils nethogs
```

Descarga el repositorio o descomprime el paquete de fuente. Desde la raíz:

```bash
./install.sh --background
~/.local/bin/vigia open
```

El instalador compila primero `desktop/target/release/vigia-desktop` y solo sustituye la instalación previa si la compilación tuvo éxito. Crea el launcher **Vigía** y opcionalmente el servicio systemd de usuario. **No abre Chrome ni ningún navegador externo.** La ventana nativa usa WebKitGTK 4.1, el motor de Tauri en Linux, y el compositor Wayland. El backend Python queda separado, sin privilegios, y no usa Electron ni Node en ejecución. Cargo puede descargar dependencias en la primera compilación; no hay Cargo.lock generado en esta entrega porque el laboratorio no dispone de Rust/SDK de Tauri. La primera compilación generará ese archivo para futuras compilaciones reproducibles.

Si había una instalación FlowNet 0.1, se reutiliza su carpeta de datos de usuario, el instalador detiene solo sus servicios/procesos identificados y mueve el launcher antiguo a un respaldo. No elimina tu historial. Para iniciar sin servicio persistente, omite `--background`.

### Medición por aplicación

De manera deliberada solo NetHogs se eleva, nunca Vigía:

```bash
vigia capture
# o la interfaz que corresponda, como aparece en el panel:
vigia capture --interface wlp0s20f3
```

Ctrl+C detiene la captura. La GUI muestra estado de captura activo/inactivo, guarda cantidades por proceso y conserva las anteriores. No registra contenido ni guarda paquetes.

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
`vigia/core.py`: contadores del kernel y parser NetHogs. `store.py`: SQLite y agregación. `monitor.py`: capturas, estado y geolocalización manual. `server.py`: API loopback con token de sesión, Host/Origin y límite de entrada. `desktop/`: Tauri 2, una ventana con navegación limitada a la sesión de localhost, sin comandos IPC ni plugins de ejecución. `static/`: interfaz sin dependencias de frontend en ejecución. Se permite exportar CSV de las dos rutas previstas a la carpeta Descargas con nombres únicos; no se permiten nuevas ventanas ni navegación externa. La URL local nunca se abre en navegador por defecto ni como fallback. El launcher no pasa tokens por argumentos de proceso.

## Limitaciones y privacidad
- Los contadores pertenecen a este equipo, no a todos los dispositivos del router. No sumamos túneles y tarjetas físicas porque duplicaría el tráfico. Puedes seleccionar cada interfaz por separado.
- Solo se mide lo observado desde el arranque del colector. Si se reinicia o se pierde una interfaz, comienza otra base sin retroceder contadores. El presupuesto corresponde a la interfaz elegida.
- NetHogs atribuye TCP/UDP según procesos visibles; tráfico corto o encapsulado puede quedar sin atribuir o asignarse al VPN. Los totales de proceso no tienen por qué coincidir con contadores kernel.
- No se ejecutan pruebas activas de velocidad que consuman datos, no se cambia firewall ni se limita el tráfico automáticamente. El presupuesto muestra avisos; no corta el internet.
- La consulta de IP es opcional y usa HTTPS hacia ipwho.is. No se inspeccionan URLs visitadas ni contenido de paquetes.
- El servicio systemd de usuario dura mientras la sesión lo permita; no se habilita lingering. Para detenerlo: `systemctl --user stop vigia.service`.
- Los datos se guardan en `$XDG_DATA_HOME/vigia` (por defecto `~/.local/share/vigia`); si existía FlowNet, se usa su directorio histórico. Conserva esa carpeta al desinstalar.

## Pruebas y validación
```bash
python3 -m unittest discover -s tests -v
node --check vigia/static/app.js
cargo test --manifest-path desktop/Cargo.toml
cargo build --release --manifest-path desktop/Cargo.toml
```

Pruebas gráficas opcionales (requiere Playwright y Chromium instalados):

```bash
PYTHONPATH=. python3 tests/browser_check.py
```

El backend y la API se validaron con fixtures deterministas; consultas IP reales, captura NetHogs privilegiada, ventana Tauri y Wayland reales necesitan ejecutarse en EndeavourOS. No se declara que la ventana Tauri haya sido compilada en el laboratorio cuando el SDK no está instalado.

## Fuentes técnicas
- [Tauri 2: requisitos](https://v2.tauri.app/start/prerequisites/)
- [Tauri WebviewWindowBuilder](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html)
- [Contadores de Linux](https://docs.kernel.org/networking/statistics.html)
- [Manual de NetHogs](https://man.archlinux.org/man/nethogs.8)
- [ipwho.is](https://ipwhois.io/documentation)

## Desinstalar (sin borrar tus datos)

```bash
systemctl --user disable --now vigia.service
rm -f ~/.config/systemd/user/vigia.service ~/.local/share/applications/vigia.desktop ~/.local/bin/vigia
systemctl --user daemon-reload
rm -rf ~/.local/share/vigia-app
```

Ajusta las rutas si usas XDG_DATA_HOME o XDG_CONFIG_HOME personalizados. La alternativa `vigia open --gtk` es explícita, solo si tienes GTK4/WebKitGTK 6.0; tampoco abre un navegador externo.
