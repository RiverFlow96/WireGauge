# FlowNet
**Control de red local, diseñado para Linux.** Monitorización en tiempo real, tráfico por aplicación, historial persistente e identidad de la conexión. Interfaz en español, temas claro/oscuro, compatible con navegador y ventana GTK/Wayland.

## Instalar en EndeavourOS / Arch Linux

```bash
git clone https://github.com/RiverFlow96/FlowNet.git
cd FlowNet
sudo pacman -S --needed python iproute2 iputils nethogs
# Opcional para ventana nativa GTK/Wayland (sin Electron):
sudo pacman -S --needed python-gobject gtk4 webkitgtk-6.0
./install.sh --background
flownet open
```

Si `~/.local/bin` no está en PATH, usa `~/.local/bin/flownet open`. El instalador no usa sudo ni cambia configuración de red. `--background` habilita un servicio systemd de usuario para mantener el registro mientras tu sesión está activa. Sin ese argumento, se inicia el servicio al abrir el panel. La instalación y la ventana nativa requieren validación física en EndeavourOS; el panel también funciona con `flownet open --browser`.

### Captura por aplicación

```bash
flownet capture
# o selecciona una interfaz explícita, p. ej.:
flownet capture --interface wlan0
```

NetHogs solicita sudo en la terminal; **no ejecutes FlowNet como root**. Solo NetHogs se eleva, no la GUI ni la base de datos. Ctrl+C para detener. Puedes elegir la interfaz real que aparece en FlowNet; no uses `wlan0` si tu sistema tiene otro nombre. No se conceden capacidades al binario ni se instala un daemon privilegiado. Solo se capturan cantidades por proceso TCP/UDP, nunca se almacenan archivos de captura o contenido de paquetes.

## Qué incluye v0.1.0

- Descarga/subida actuales medidas de `/proc/net/dev`, gráfico móvil de 120 muestras.
- Total RX/TX por interfaz desde el kernel; consumo observado hoy, mes actual y desde primera medición.
- Historial SQLite diario por interfaz (hasta 366 días) y minutal (30 días); CSV exportable, también por aplicación.
- Aplicaciones: NetHogs, tráfico RX/TX acumulado, velocidades, filtrado y periodo.
- Interfaces: IP local IPv4/IPv6, dirección MAC, enlace, puerta de enlace, errores/descartes y DNS.
- Sockets TCP/UDP locales y remotos mediante `ss`, sin consultas DNS, con los procesos visibles al usuario.
- Diagnóstico manual: latencia y pérdida ICMP hacia la puerta de enlace de la interfaz seleccionada.
- Detección heurística de túneles VPN; selección de interfaz para evitar contar dos veces tráfico virtual y físico.
- IP pública, país/ciudad e ISP mediante consulta manual a ipwho.is. Geo-IP es aproximación y puede corresponder a VPN/proxy.
- Presupuesto mensual de datos en GB decimales, alertas visuales al superar umbrales, tema y unidades configurables.
- Ventana nativa GTK 4 + WebKitGTK 6 cuando están disponibles; fallback navegador. No usa una API de IA ni servicios de pago.

## Interpretación y límites

- El consumo es del equipo donde corre FlowNet, no de todos los equipos del router. No se puede reconstruir el tráfico anterior a instalar/arrancar el colector. Al cambiar interfaz se consulta otro historial; el total seleccionado no suma todas las interfaces.
- NetHogs agrupa por proceso, no por identidad exacta de una app para procesos con nombres iguales. El resultado puede omitir conexiones breves o tráfico sin atribución. Las cifras NetHogs y kernel no tienen por qué coincidir por cabeceras, retransmisiones y túneles. En VPN, capturar la interfaz física puede atribuir tráfico cifrado al proceso VPN; captura el túnel para examinar aplicaciones detrás de la VPN, por separado.
- El panel no modifica rutas/firewall, no bloquea aplicaciones ni corta el acceso a internet al superar el presupuesto. No realiza un test de velocidad activo que gaste datos; muestra las velocidades **reales en uso**.
- Los errores del contador o la pérdida de una interfaz se muestran, y una caída de contador inicia otra base, sin añadir negativos.
- Por privacidad, el endpoint local usa un token aleatorio; se escucha solo en 127.0.0.1. Los endpoints rechazan Host inesperado y el navegador no puede enviar lecturas desde otro origen. No abras el puerto a la red ni compartas la URL con terceros. La consulta de IP es externa y voluntaria. La información sobre URLs visitadas y contenido no se recoge.
- El servicio user systemd sigue mientras la sesión lo permita. No arranca como root y no habilita lingering. Para detener: `systemctl --user stop flownet.service` si es servicio, o detener el PID de FlowNet si se abrió sin servicio. No se detiene al cerrar el navegador.

## Desarrollo

```bash
python3 -m unittest discover -s tests -v
python3 -m flownet serve
# En otra terminal:
python3 -m flownet open --browser
```

El navegador de integración requiere opcionalmente Playwright/Chromium; las pruebas unitarias no necesitan paquetes externos. La base de datos está en `${XDG_DATA_HOME:-~/.local/share}/flownet/traffic.sqlite3`; la configuración también queda local. Para consultar los paquetes oficiales: [contadores Linux](https://docs.kernel.org/networking/statistics.html), [NetHogs en Arch](https://man.archlinux.org/man/nethogs.8), [API geolocalización](https://ipwhois.io/documentation).

## Seguridad, instalación y desinstalación

`./install.sh` copia código local a `~/.local/share/flownet-app`, crea el launcher y la unidad de usuario. Para quitar la aplicación, ejecuta:

```bash
systemctl --user disable --now flownet.service
rm -f ~/.config/systemd/user/flownet.service ~/.local/share/applications/flownet.desktop ~/.local/bin/flownet
systemctl --user daemon-reload
rm -rf ~/.local/share/flownet-app
```

Conserva los datos por defecto. La carpeta `~/.local/share/flownet` contiene tu historial privado; solo bórrala tú si deseas reiniciar el historial. Esta ruta puede cambiar si usas XDG_DATA_HOME.

## Arquitectura

`core.py`: métricas del kernel y parser de NetHogs. `store.py`: persistencia y agregaciones. `monitor.py`: muestreo y estado. `server.py`: API local protegida. `__main__.py`: servicio, captura y launcher. `static/`: HTML/CSS/JS sin dependencias externas. No se distribuye NetHogs dentro del proyecto; se usa el paquete independiente instalado por el usuario.
