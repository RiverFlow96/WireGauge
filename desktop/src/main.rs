//! Native Tauri shell. The local unprivileged collector serves a same-origin UI; no IPC commands
//! or shell plugins are exposed to the webview. No external navigation or browser launcher.
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, Url, WebviewUrl, WebviewWindowBuilder};
use tauri::webview::{DownloadEvent, NewWindowResponse};

fn validated_dashboard(value: &str) -> Result<Url, String> {
    if value.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace()) {
        return Err("La URL local contiene caracteres inválidos.".into());
    }
    let url = Url::parse(value).map_err(|_| "URL de sesión inválida")?;
    let token = url.path().trim_matches('/');
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != format!("/{token}/")
        || token.len() < 32 || token.len() > 128
        || !token.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err("El colector debe proporcionar una URL loopback privada.".into());
    }
    Ok(url)
}

fn within_dashboard(url: &Url, base: &Url) -> bool {
    url.origin() == base.origin()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with(base.path())
}

fn export_prefix(url: &Url, base: &Url) -> Option<&'static str> {
    if !within_dashboard(url, base) {
        return None;
    }
    match url.path().strip_prefix(base.path())? {
        "api/export" => Some("wiregauge-historial"),
        "api/export-apps" => Some("wiregauge-aplicaciones"),
        _ => None,
    }
}

fn unused_path(directory: &Path, prefix: &str) -> Option<PathBuf> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis();
    for i in 0..100 {
        let path = directory.join(format!("{prefix}-{stamp}-{i}.csv"));
        if !path.exists() { return Some(path); }
    }
    None
}

const STARTUP_TIMEOUT: Duration = Duration::from_secs(12);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_URL_LINE: u64 = 512;

/// Own only a backend we ourselves spawned. Closing stdin requests graceful
/// shutdown, and an unresponsive child is reaped after a bounded interval.
struct BackendChild(Child);
impl BackendChild {
    fn shutdown(&mut self) {
        drop(self.0.stdin.take());
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        loop {
            match self.0.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                _ => break,
            }
        }
        // This is our child handle, not a PID from a session file. Never signal
        // or stop a systemd-managed backend that provided an existing URL.
        if self.0.kill().is_ok() {
            let _ = self.0.wait();
        } else {
            let _ = self.0.try_wait();
        }
    }
}
impl Drop for BackendChild {
    fn drop(&mut self) { self.shutdown(); }
}

fn read_url_line(reader: impl Read) -> io::Result<String> {
    let mut line = Vec::new();
    let mut bounded = BufReader::new(reader).take(MAX_URL_LINE + 1);
    bounded.read_until(b'\n', &mut line)?;
    if line.is_empty() || line.len() as u64 > MAX_URL_LINE || line.pop() != Some(b'\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid backend handshake"));
    }
    if line.last() == Some(&b'\r') { line.pop(); }
    String::from_utf8(line).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid backend handshake encoding"))
}

fn bundled_backend() -> Result<(Url, BackendChild), String> {
    let exe = env::current_exe().map_err(|_| "No se pudo localizar WireGauge.")?;
    let directory = exe.parent().ok_or("No se pudo localizar la carpeta de WireGauge.")?;
    let name = if cfg!(target_os = "windows") { "wiregauge-backend.exe" } else { "wiregauge-backend" };
    let path = directory.join(name);
    let metadata = fs::symlink_metadata(&path)
        .map_err(|_| "No se encontró el backend junto al ejecutable. Reinstala WireGauge.")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("El backend de WireGauge no es un archivo normal junto al ejecutable.".into());
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o022 != 0 {
            return Err("El backend local tiene permisos de escritura inseguros.".into());
        }
    }
    // Tauri externalBin places the target-specific sidecar next to this executable.
    // No PATH fallback, arbitrary executable path, shell, IPC, or URL in arguments.
    let mut cmd = Command::new(path);
    cmd.arg("--parent")
        .current_dir(directory)
        .env_remove("WIREGAUGE_DASHBOARD_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = BackendChild(cmd.spawn().map_err(|_| "No se pudo iniciar el backend local de WireGauge.")?);
    let stdout = child.0.stdout.take().ok_or("No se pudo establecer la comunicación privada con el backend.")?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || { let _ = tx.send(read_url_line(stdout)); });
    // The token is never placed in argv, UI logs, error messages or files here.
    let raw = rx.recv_timeout(STARTUP_TIMEOUT)
        .map_err(|_| "El backend local no respondió a tiempo. Cierra otra instancia si está abierta.")?
        .map_err(|_| "El backend local no pudo iniciar. Comprueba si otra instancia está en ejecución.")?;
    let url = validated_dashboard(&raw)?;
    Ok((url, child))
}

fn start() -> Result<(), String> {
    let (base, mut child) = match env::var("WIREGAUGE_DASHBOARD_URL") {
        Ok(raw) => (validated_dashboard(&raw)?, None),
        Err(env::VarError::NotPresent) => {
            let (url, owned) = bundled_backend()?;
            (url, Some(owned))
        }
        Err(_) => return Err("No se pudo leer la sesión local.".into()),
    };
    let app = tauri::Builder::default()
        .setup(move |app| {
            let nav_base = base.clone();
            let download_base = base.clone();
            let download_dir = app.path().download_dir().ok();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(base.clone()))
                .title("WireGauge · Monitor de red")
                .inner_size(1320.0, 840.0)
                .min_inner_size(760.0, 540.0)
                .center()
                .resizable(true)
                .decorations(true)
                .incognito(true)
                .enable_clipboard_access()
                .on_navigation(move |url| within_dashboard(url, &nav_base))
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_download(move |_webview, event| {
                    match event {
                        DownloadEvent::Requested { url, destination } => {
                            let Some(prefix) = export_prefix(&url, &download_base) else { return false };
                            let Some(dir) = download_dir.as_ref() else { return false };
                            if fs::create_dir_all(dir).is_err() { return false; }
                            if let Some(path) = unused_path(dir, prefix) {
                                *destination = path;
                                true
                            } else { false }
                        }
                        _ => true,
                    }
                })
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        // Tauri's error details can contain the private dashboard URL.
        .map_err(|_| "No se pudo iniciar la ventana nativa de WireGauge.")?;
    app.run(move |_, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            drop(child.take()); // sends EOF to the owned backend and reaps it
        }
    });
    Ok(())
}

fn show_error(message: &str) {
    eprintln!("WireGauge: {message}");
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK, MB_ICONERROR};
        let title: Vec<u16> = "WireGauge".encode_utf16().chain(std::iter::once(0)).collect();
        let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        // A release GUI has no console: show a native failure message instead.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }
}

fn main() {
    if let Err(message) = start() {
        show_error(&message);
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GOOD: &str = "http://127.0.0.1:8123/abcdefghijklmnopqrstuvwxyz_0123456789/";
    #[test] fn only_local_private_urls() {
        assert!(validated_dashboard(GOOD).is_ok());
        assert!(validated_dashboard("https://evil.test/abcdefghijklmnopqrstuvwxyz_0123456789/").is_err());
        assert!(validated_dashboard("http://127.0.0.1:8123/short/").is_err());
        assert!(validated_dashboard("http://user@127.0.0.1:8123/abcdefghijklmnopqrstuvwxyz_0123456789/").is_err());
    }
    #[test] fn bounded_backend_handshake() {
        assert_eq!(read_url_line(format!("{GOOD}\n").as_bytes()).unwrap(), GOOD);
        assert_eq!(read_url_line(format!("{GOOD}\r\n").as_bytes()).unwrap(), GOOD);
        assert!(read_url_line(GOOD.as_bytes()).is_err());
        assert!(read_url_line(vec![b'x'; 600].as_slice()).is_err());
        assert!(read_url_line([0xff,b'\n'].as_slice()).is_err());
        assert!(validated_dashboard(&format!("{GOOD}\n")).is_err());
    }
    #[test] fn restrict_navigation_and_exports() {
        let base = validated_dashboard(GOOD).unwrap();
        assert!(within_dashboard(&base.join("api/state").unwrap(), &base));
        assert!(!within_dashboard(&"http://127.0.0.1:9999/".parse().unwrap(), &base));
        assert!(!within_dashboard(&base.join("../").unwrap(), &base));
        assert_eq!(export_prefix(&base.join("api/export-apps?period=today").unwrap(), &base), Some("wiregauge-aplicaciones"));
        assert_eq!(export_prefix(&base.join("api/state").unwrap(), &base), None);
    }
}
