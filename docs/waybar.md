# WireGauge en Waybar (Hyprland / Wayland)

Esta integración está incluida en la [release 0.8.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0). La release pública 0.5.0 no contiene el comando. No modifica tu configuración existente ni
instala un servicio. Usa el módulo custom de Waybar conforme a su
[documentación oficial](https://github.com/Alexays/Waybar/blob/master/man/waybar-custom.5.scd).

## 1. Obtener el comando nativo

Si tienes WireGauge instalado desde fuente en esta versión, su launcher ya
acepta:

```bash
~/.local/bin/wiregauge waybar
```

La salida es exactamente un objeto JSON por línea, con texto, tooltip y clases
CSS. No necesitas abrir una ventana.

**Sin instalar la interfaz Tauri ni iniciar WireGauge:** desde el checkout de
esta versión:

```bash
cargo build --locked --release --manifest-path native/Cargo.toml --features backend --bin wiregauge-backend
install -Dm755 native/target/release/wiregauge-backend ~/.local/bin/wiregauge-waybar
~/.local/bin/wiregauge-waybar waybar
```

Si utilizas este ejecutable independiente, usa el nombre
`wiregauge-waybar` en el campo `exec` del ejemplo.

Para el AppImage **0.8.0 o posterior**, después de verificar el checksum
del release, también puedes extraer su binario nativo (el AppImage 0.5.0
no contiene el comando). En un directorio de trabajo vacío:

```bash
/path/to/WireGauge-v0.8.0-linux-x86_64.AppImage --appimage-extract
install -Dm755 squashfs-root/usr/bin/wiregauge-backend ~/.local/bin/wiregauge-waybar
```

El binario extraído se mantiene separado del programa gráfico. Cuando actualices
la app, actualiza también esta copia manual. No se requiere captura ni root.

## 2. Añadir a tu configuración Waybar

En la lista `modules-right` (o left/center) de tu configuración **existente**,
añade `"custom/wiregauge"`; no elimines los módulos que utilizas. Copia el bloque
siguiente dentro del objeto de configuración de la barra en
`~/.config/waybar/config.jsonc` o `config`, según tu instalación:

```json
"custom/wiregauge": {
    "exec": "\"$HOME/.local/bin/wiregauge\" waybar",
    "return-type": "json",
    "interval": 2,
    "format": "<span foreground=\"#adf169\" weight=\"bold\">◎</span>  {text}",
    "tooltip": true,
    "escape": true,
    "exec-on-event": false
}
```

Sustituye `wiregauge` por `wiregauge-waybar` si instalaste el binario
independiente. Usa un intervalo de 2 segundos o superior. Es un comando
one-shot, no un proceso continuo: no uses `restart-interval` para este módulo.
El [JSONC de ejemplo](../packaging/waybar/config.jsonc) contiene lo mismo.

Incorpora el [CSS](../packaging/waybar/style.css) a tu estilo actual para
obtener la misma identidad **Radar** que la app: grafito verdoso, tipografía
monoespaciada, detalle lima (la marca) y borde de estado lima/ámbar/gris.
El borde inferior cian indica túnel detectado sin ocultar un estado parcial.
El símbolo de radar es texto estático, sin necesidad de iconos o fuentes externas.
El tooltip mantiene la estética general de tu Waybar; no cambiamos globalmente
ningún otro módulo. Si prefieres que el módulo herede todos los colores de tu
tema, omite el CSS y emplea `"format": "{text}"`.
Vuelve a cargar Waybar mediante el método que ya utilices en Hyprland. No es
necesario cambiar tu `hyprland.conf`.

## 3. Qué muestra

- **↓ / ↑**: tasas de descarga y subida reales del adaptador que muestra el
  tooltip. Si el contador se reinicia, la dirección afectada aparece como
  `—` hasta que existan dos muestras válidas; cero medido se muestra como cero.
- **Interfaz y estado**: nombre del adaptador y estado local cuando se conocen.
- **VPN**: detección de un túnel del sistema operativo. No confirma la ubicación,
  proveedor concreto ni estado de anonimato. Si la ruta no puede observarse,
  indica desconocido. No realiza solicitudes de IP pública.
- **Consumo hoy**: RX y TX registrados por WireGauge para esa interfaz, no una
  estimación de todo el sistema. Si no hay datos registrados es desconocido,
  no cero. Nunca se suma el túnel a la interfaz física.

Si el backend compatible está activo, el módulo hace una única consulta a su
API privada local, con su configuración de interfaz. Las velocidades siempre se muestran en bytes por segundo, con escala decimal. Conserva el
historial aunque la ventana esté cerrada si ya usabas servicio de fondo.
Si no está activo, lee dos snapshots del kernel separados por 250 milisegundos,
usa la selección automática y las unidades en bytes/s. Así obtiene velocidades
sin iniciar un servicio nuevo ni modificar la base de datos. En ese modo el
consumo diario está explícitamente ausente. No hay terminal persistente ni
llamadas a modelos de IA.

La consulta privada no supera 450 milisegundos; si falla, recurre a la medición
local. El origen exacto (colector o kernel) se muestra en el tooltip. No se
imprimen tokens de sesión ni rutas privadas. Las pruebas verifican una API
confinada a loopback y la salida JSON del ejecutable nativo; el aspecto en tu
instalación gráfica de Waybar depende de la configuración y tipografía propias.
