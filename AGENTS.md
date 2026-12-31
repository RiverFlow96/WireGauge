# WireGauge
- Nunca ejecutar la GUI o el almacenamiento como root. Solo elevar NetHogs mediante el helper root-owned fijo o la CLI explícita; no usar sudo en el colector, GUI ni DB.
- No almacenar contenido de paquetes, URLs personales, credenciales ni tokens de servicio.
- La API es exclusivamente loopback, con token/Host/Origin y tamaño de carga limitado.
- No sumar contadores de interfaz VPN con interfaz física sin una definición explícita.
- Toda cifra debe provenir de medición real; estados sin capturar deben aparecer como tales.
- Ejecutar `python3 -m unittest discover -s tests -v` y comprobar la interfaz al modificarla.
- Documentar cambios visibles en CHANGELOG.md y limitaciones en README.md.

- El nombre público en inglés es WireGauge. Mantener compatibilidad con datos Vigía/FlowNet.
- Usar las pruebas Rust de native/ y preservar aislamiento de la captura Proton. No alterar kill switch ni desactivar VPN automáticamente.
