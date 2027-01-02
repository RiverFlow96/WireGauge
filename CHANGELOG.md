# Changelog

## 0.8.0 — 2027-01-02
- [Release publicada](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0): AppImage Linux y NSIS Windows x86-64 con SHA256SUMS; pruebas nativas y auditoría verificadas en [CI 53075837391](https://github.com/RiverFlow96/WireGauge/actions/runs/53075837391). Instaladores manuales sin firma de código; los assets diferenciales firmados siguen pendientes.
- Prueba de velocidad nativa de descarga, subida, latencia HTTP mediana y variación de latencia. Dos modos con carga útil máxima de 2,4 MB y 27,85 MB, adaptativos y cancelables; las mediciones son bajo demanda, sin subir archivos personales.
- Nueva vista con resultados en bytes/s y tamaños de muestra, progreso y errores explícitos. El monitor sigue disponible durante las pruebas; ruta del sistema sin modificar VPN ni firewall.

## 0.7.0 — hito de desarrollo incluido en 0.8.0
- Velocidades en bytes por segundo con prefijos decimales en panel, gráfica, aplicaciones, velocidad nominal de enlace y Waybar. Las preferencias de bits antiguas se normalizan sin modificar contadores, historial ni CSV.
- Actualizaciones Linux diferenciales por archivo: manifiesto Ed25519 v2 firmado, tamaño/SHA-256 por componente, reutilización verificada, descarga solo de archivos distintos, staging privado y swap/rollback atómico sin sustituir datos ni helper.
- AppImage diferencial por bloques de 1 MiB identificados por contenido. Verifica base, bloques y SHA-256 final; conserva la imagen original y nunca ejecuta ni reemplaza automáticamente el binario.
- Ajustes muestra bytes previstos, reutilización y componentes o bloques faltantes; cualquier descarga completa necesita consentimiento adicional. Sin delta firmado/clave confiable se ofrece alternativa manual, no se baja el paquete completo en silencio.
- Herramienta mantenedor para preparar assets diferenciales firmados después de verificar los paquetes nativos; no publica ni crea claves de producción. Windows NSIS permanece manual.

## 0.6.0 — hito de desarrollo incluido en 0.8.0
- Animación de apertura sincronizada con el primer render del panel (o su error explícito); permanece al menos 1,5 s desde que se pinta, sin apagarse durante la espera del colector, y se puede omitir o reducir.
- Integración nativa Linux con Waybar: comando `wiregauge waybar`, una sola línea JSON por consulta y tooltip con velocidad, interfaz, túneles y consumo diario observado.
- Reutiliza el colector activo mediante una consulta privada y acotada; sin colector, mide dos snapshots del kernel sin abrir la aplicación, escribir SQLite o arrancar otro servicio. Datos desconocidos aparecen como tales.
- Tema Radar de WireGauge en el módulo: superficie grafito, detalle lima, tipografía monoespaciada y bordes de estado/VPN, sin modificar el tema global. Configuración JSONC y CSS separadas para Hyprland/Waybar, sin editar la instalación o configuración del usuario. Sin dependencias nuevas, sin elevación, sin consultas externas ni consumo IA.

## 0.5.1 — hito de desarrollo incluido en 0.8.0
- Los contadores de interfaz siguen registrándose si falla la consulta de metadatos; se muestra el estado parcial y se suspende atribución hasta recuperar la ruta. No se inventan túneles, direcciones ni velocidades.
- Se rechazan muestras vacías o no monotónicas sin perder la referencia de contadores; el protocolo WG1 evita emitir cabeceras parciales por claves inválidas.
- Índices SQLite por adaptador para consultas de historial, minutos y aplicaciones, conservando las tablas y datos anteriores.
- Actualizaciones: muestra la última publicación aunque coincida con la instalada, distingue errores de consulta y publicaciones sin paquete compatible, y presenta un AppImage/instalador manual compatible con su SHA256SUMS. No habilita instalación automática sin firma ni convierte el actualizador legado en uno binario.

## 0.5.0 — 2026-12-31
- Marca lateral completa en escritorio y móvil: dimensiones responsivas, sin recortar el nombre; rail de iconos solo en el breakpoint compacto.
- Nueva presentación de inicio: logo oficial, radar y nombre animados, transición hacia la barra lateral; se omite al interactuar o reducir movimiento. Sin simular carga ni detener la medición.
- Migración de ejecución a Rust: API privada, monitor, SQLite compatible, configuración, captures Linux, updater firmado de instalación fuente y launcher Tauri. Sin Python en la aplicación instalada.
- Plataforma Windows nativa con IP Helper API: contadores por interfaz, metadatos IP/DNS/gateway, historial y sockets/PID. La atribución de bytes por proceso y control Proton permanecen limitados a Linux.
- Instalación AppImage Linux y NSIS Windows por CI nativa x86_64; hashes SHA-256, publicación conjunta solo tras las pruebas. El canal de instalación manual no es una firma de código.
- Revisión de seguridad: validación HTTP/archivos/SQLite, helper root, sesión y actualizaciones, y revisión de dependencias RustSec.

## 0.4.0 — 2026-12-31
- Animación breve de apertura inspirada en radar, sin bloquear la interfaz ni fingir progreso; desactivable.
- Personalización persistente: cuatro acentos con contraste comprobado en tema claro/oscuro, densidad cómoda/compacta, rango inicial de gráfica (30/60/120 s), movimiento reducido.
- Respeto de preferencias del sistema, inicialización sin parpadeo de tema y preservación de historial/configuración.

## 0.3.2 — 2026-12-31
- Centro de actualizaciones manual en Ajustes: canal GitHub estable, verificación Ed25519 y SHA-256, preparación explícita de paquete completo y actualización/rollback atómicos mediante CLI independiente.
- Sin publicación o clave de confianza no se descargan paquetes. No se sustituye SQLite ni el helper privilegiado.

## 0.3.1 — 2026-12-31
- Atlas VPN de ancho completo: mapa cartográfico, retícula, marcadores de país y leyenda diferenciada para última IP verificada y destino. Selección por mapa o teclado, diseño claro/oscuro y reflujo móvil.
- El instalador reconoce daemons antiguos que usan una carpeta de historial con otro nombre. Espera la liberación real del bloqueo sin eliminar historial o archivos de sesión; aborta con explicación si no se libera.

## 0.3.0 — 2026-12-31
- Renombrado a **WireGauge**, con datos históricos de Vigía/FlowNet conservados.
- Colector Rust compilado: lectura del kernel y deltas monotónicos, con protocolo acotado y reinicio limpio. SQLite/API se mantienen temporalmente en Python.
- Captura sin terminal desde Aplicaciones mediante Polkit y helper fijo root-owned; separación entre adaptador físico y túnel VPN.
- Mapa mundial offline y solicitud de destinos mediante CLI oficial Proton; no se eluden restricciones de Free.
- Tablas con columnas fijas adaptables, nombres largos recortados y argumentos de procesos excluidos de nuevos registros y vistas históricas.

## 0.2.0 — 2026-12-31
- Nueva identidad **Vigía**, icono radar y rediseño de consola de instrumentación.
- Ventana Tauri 2 con launcher y sin fallback de navegador; WebKitGTK 4.1.
- Gráfica con intervalos 30/60/120 s y pausa visual, lectura destacada de pico y consumo total.
- Exportación CSV restringida a rutas locales y descarga a carpeta Descargas con nombre único.
- Migración conservadora de launcher/daemon anterior e historial reutilizado.
- Ajustes de contraste, foco, semántica, estados vacíos, densidad y navegación responsiva.
## 0.1.0 — 2026-12-31
- Monitor de red Linux, historial SQLite, interfaces, conexiones, captura NetHogs, IP y presupuesto.
