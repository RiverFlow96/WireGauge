# WireGauge — sistema de diseño 0.2
## Design read
Herramienta de observación de red Linux para personas técnicas; lenguaje sobrio, tablero de instrumentación, denso pero legible. Se aplican selectivamente los principios de Taste Frontend (anti-default, consistencia, contenido sobre adorno); su sección de exclusiones indica que no se deben imponer patrones de landing sobre dashboards. UI/UX Pro Max dirige interacción, accesibilidad, tablas, navegación y datos. Su buscador de paletas no está montado en este entorno: diseño manual con sus reglas verificables, no resultado de búsqueda inventado.
## Diales
Variación 4/10 (estructura predecible), movimiento 2/10 (feedback breve y pausa), densidad 7/10 (telemetría).
## Identidad
- Radar verde: foco en actividad de red, no degradados decorativos.
- Oscuro: fondo #111614, superficie #1a211d, texto #edf2eb, secundario #b0bcb1, verde #adf169. Subida #82cbdc, aviso #ffc17e.
- Claro: fondo #eff3eb, superficie blanca, texto #1e2b21, secundario #44594a, acento #326b21, subida #126878.
- Tipografía: sistema Noto/IBM Plex Sans; números IBM Plex Mono/monoespaciada, sin red.
- Radios 6–10 px, bordes finos, sin sombras decorativas. Espaciado 8/12/16/20/26 px.
## Jerarquía
Vista general: gráfico dominante con descarga/subida/pico, controles de 30/60/120 s y pausa; identidad de conexión aparte. Debajo consumos y procesos. Otras vistas presentan tablas y ajustes sin marketing.
## Accesibilidad
Foco visible, navegación semántica, etiquetas accesibles, estado explícito, contraste AA, movimiento reducido, reflujo a 480px, texto sin datos diferenciado de tráfico real nulo. Evitar falsas métricas.

## VPN e interfaz de datos 0.3
Mapa offline de Natural Earth, selector de países accesible equivalente y estados de conexión explícitos. Las tablas tienen table-layout fijo, overflow local y elipsis; la interfaz física y el túnel están etiquetados por separado. Sin dependencia de mapas externos. La búsqueda de base de datos de la skill no estaba disponible; se usa la guía manual de accesibilidad y densidad de información, sin atribuir un resultado de búsqueda inexistente.

## Atlas VPN 0.3.1
Atlas a ancho completo, oceanos carbón/petróleo y tierras salvia, retícula geográfica tenue y etiquetas oceánicas. Salida IP verificada: anillo verde y sombreado. Destino elegido: rombo cian y borde discontinuo; no implica conexión. Dos lecturas textuales, selector nativo accesible, estado vacío/error explícito, movimiento reducido y sin mapas remotos. Los marcadores son puntos interiores calculados por país, nunca la ubicación física de la IP.

## Actualizaciones 0.3.2
El centro vive dentro de Ajustes; usa el mismo panel, contraste y tokens de color.
Versión instalada y disponible no se confunden. El estado de confianza y el resultado
son texto visible y anunciado; solo la descarga confirmada habilita instrucciones de
instalación separadas. Sin animaciones, sin consulta externa automática.

## Personalización 0.4.0
Radar de arranque de 950 ms como tarjeta decorativa de apertura, sin overlay
modal o clics interceptados, línea de barrido única sobre anillos concéntricos.
La app no espera una animación para mostrar mediciones. Preferencia local o del
sistema pueden eliminarla. Cuatro acentos (Radar verde, Ocean azul, Iris violeta,
Ember coral) usan pares claros/oscuros validados con contraste AA; no cambian
los colores semánticos de estado del mapa. Densidad compacta conserva jerarquía
y reduce padding, y cómoda preserva diseño original. Rango inicial separado del
control en la sesión.
