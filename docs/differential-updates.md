# Actualizaciones diferenciales — WireGauge 0.8.0

**Estado:** implementación incluida en WireGauge 0.8.0. La [release publicada](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0) contiene instaladores manuales y SHA256SUMS, no assets diferenciales firmados. Las versiones antiguas (incluida 0.5.0) no conocen este protocolo; se requiere instalación inicial manual de 0.8.0 y una publicación posterior con assets firmados para preparar actualización diferencial.
La firma del canal, descrita a continuación, requiere una clave de confianza
provisionada independientemente. WireGauge nunca descarga ni instala una clave
pública de confianza desde el propio canal que pretende autenticar.

## Cómo funciona el botón

1. **Buscar actualizaciones** consulta el release estable de GitHub, descarga
   solamente el pequeño manifiesto diferencial y su firma si están disponibles,
   verifica la firma Ed25519, comprueba la instalación local y calcula qué falta.
2. **Descargar cambios** muestra los bytes de contenido que se descargarán y
   los que se reutilizan. La estimación no incluye los pocos bytes de metadatos,
   cabeceras TLS/HTTP y redirecciones. No se descarga ningún paquete de datos
   hasta confirmar.
3. Se verifican tamaño y SHA-256 de cada componente y se reconstruye una
   instalación completa privada. Se verifica de nuevo antes de aplicar.
4. Si todos los archivos cambiaron, no existe ninguna porción reutilizable, o
   solo existe un ZIP completo legado, se exige **confirmación explícita de
   descarga completa**. Un fallo de verificación jamás activa una descarga
   completa automática. Una release sin firma o sin clave utilizable solo
   puede ofrecer su enlace de descarga manual.

No se usan tokens de IA, servicios de pago, privilegios elevados, ni se cambia
el historial de red, SQLite, configuración, helper NetHogs o servicio de usuario.

### Linux: instalación desde fuente

El manifiesto v2 contiene los tres archivos administrados:
`wiregauge-backend`, `wiregauge-desktop` e `icon.svg`, con su tamaño y SHA-256.
Se compara cada archivo local. Solo se solicitan los archivos cuyos bytes
difieren; los demás se copian localmente y se autentican con el manifiesto.
El hash de la instalación observada al consultar debe coincidir al preparar.
No se permiten enlaces simbólicos, enlaces duros, archivos externos o ajenos,
rutas arbitrarias ni eliminaciones en el layout v2. Los tres componentes son
obligatorios; cualquier nuevo layout exige un esquema diferente explícito.

Se conserva la actualización preparada en `wiregauge-updates/v<VERSIÓN>`.
Cierra la ventana y detén el servicio si lo usas. Aplica la versión que muestra
el panel (0.7.1 es solamente un ejemplo):

```bash
systemctl --user stop wiregauge.service
wiregauge update-apply 0.7.1 --confirm
systemctl --user start wiregauge.service
```

Sin servicio, omite ambos comandos systemctl. El intercambio atómico del
directorio de la aplicación revalida la firma y los bytes completos preparados,
y conserva `wiregauge-app.rollback`. Nunca reemplaza los directorios de datos.
Si hay datos personales dentro de la carpeta de los ejecutables, la aplicación
rechaza el intercambio en lugar de eliminarlos. El rollback existente no se
sobrescribe automáticamente.

### Linux: AppImage

Un AppImage es una imagen de sistema de archivos comprimida **inmutable**. No
se modifica su contenido en el archivo original. El protocolo divide el binario
en bloques de 1 MiB (último bloque más pequeño); cada bloque se identifica por
SHA-256. Se busca cada bloque en la AppImage local ya existente, incluso si
su posición cambió. Se descargan únicamente bloques faltantes y cada bloque
repetido se solicita como máximo una vez. El manifiesto firmado contiene
también el SHA-256 de la AppImage final completa.

El resultado se escribe bajo `wiregauge-updates/v<VERSIÓN>-appimage/`, con el
manifiesto y la firma guardados. Se muestran la ruta y el SHA-256 final en
Ajustes. Cierra WireGauge y verifica de nuevo el hash antes de abrir ese
nuevo ejecutable desde el gestor de archivos. La imagen antigua queda intacta;
no se ejecuta ni reemplaza ningún binario de manera automática.

La detección requiere que el AppImage se abra como archivo regular y
ejecutable propiedad del usuario, sin enlaces simbólicos o duros ni permisos
inseguros. Si no es posible obtenerlo, el panel conserva el canal manual.
El ahorro real depende de los bloques coincidentes del archivo comprimido:
ciertas compilaciones pueden cambiar muchos bloques; **no se promete un
porcentaje fijo**. Si no se puede reutilizar ninguno se exige consentimiento
de descarga completa antes de solicitar todos los bloques.

### Windows

NSIS sigue en el canal manual: un instalador comprimido no se puede aplicar
por archivos sin un mecanismo de instalación y firma adecuado a Windows.
No se utiliza un instalador no firmado como si fuera una actualización
diferencial segura. No se solicita elevación.

## Publicación y confianza

Conserva una clave Ed25519 privada fuera del repositorio; utiliza un canal
autenticado independiente para distribuir su clave pública. Verifica la
huella antes de instalarla como `$XDG_CONFIG_HOME/wiregauge/update-public.pem`
(o `~/.config/wiregauge/update-public.pem`, modo 0600). WireGauge rechaza
firmas incorrectas y no cambia esa clave.

Después de verificar los binarios **reales** de ambos sistemas con CI, el
mantenedor puede preparar los assets Linux de la misma versión con:

```bash
python3 tools/build_differential_release.py \
  --backend native/target/release/wiregauge-backend \
  --desktop desktop/target/release/wiregauge-desktop \
  --appimage dist/WireGauge-v0.8.0-linux-x86_64.AppImage \
  --sha256sums dist/SHA256SUMS \
  --key /ruta/privada/wiregauge-signing.pem \
  --output /ruta/assets-diferenciales
```

El generador exige que la versión del backend coincida, que los ejecutables
sean ELF y que la AppImage coincida con los SHA256SUMS del build verificado.
No crea una clave de producción, no la publica ni realiza subidas. Adjunta
todos los assets generados al **borrador** de la misma release verificada
antes de hacerla visible. No sustituyas releases antiguas.
Los nombres de assets fijan repositorio, versión y arquitectura; el cliente
no acepta URLs arbitrarias indicadas por manifiestos. El ZIP legado firmado
sigue disponible como alternativa completa explícita, nunca como fallback
automático.

Una publicación CI normal sin los assets diferenciales firmados solo ofrece
los instaladores manuales. Ninguna comprobación SHA-256 aislada sustituye
la firma Ed25519 de confianza de las actualizaciones preparables.
