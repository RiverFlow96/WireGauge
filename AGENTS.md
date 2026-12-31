# WireGauge
- Aplicación nativa Linux/Windows: backend, SQLite, muestreo, servidor, servicios y launcher en Rust. Interfaz local HTML/CSS/JS dentro de Tauri. Python solo está permitido para herramientas de desarrollo/pruebas y la migración opcional de daemons previos a 0.5.
- Nunca ejecutar GUI, colector ni almacenamiento como root. Solo elevar NetHogs mediante el helper Linux fijo root-owned y consentimiento Polkit; nunca pedir elevación de Windows para simular captura por proceso.
- No almacenar contenido de paquetes, URLs personales, argumentos de comandos, credenciales ni tokens de servicio.
- API exclusivamente loopback, token de sesión/ingesta distintos, Host/Origin/CSP y tamaño limitado. No exponer IPC genérico, shell ni archivos arbitrarios.
- No sumar contadores físicos y túneles VPN. Toda cifra debe provenir de medición real; capacidades ausentes deben aparecer como tales. Windows no captura bytes por proceso ni controla Proton CLI.
- Conservar esquema SQLite e historial de Vigía/FlowNet; verificar enlaces, permisos e inodos antes de manipular archivos de usuario.
- Ejecutar `cargo test --locked --manifest-path native/Cargo.toml --features backend`, smoke real `python tests/native_backend_check.py native/target/debug/wiregauge-backend`, pruebas Node de atlas/personalización y auditoría de ambos locks antes de publicar. Verificar el instalador en cada SO; un cross-check no equivale a ejecutar Windows.
- Actualizar changelog y versión coherente al entregar cambios visibles. Describir limitaciones/requisitos en README y guía. No publicar binarios sin verificar ambos paquetes. Release manual no equivale a código firmado.
- Mantener todos los tags/releases anteriores. No modificar kill switch ni conectar VPN automáticamente.
