//! Native Tauri shell. The local unprivileged collector serves a same-origin UI; no IPC commands
//! or shell plugins are exposed to the webview. No external navigation or browser launcher.
use std::{env, fs, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};
use tauri::{Manager, Url, WebviewUrl, WebviewWindowBuilder};
use tauri::webview::{DownloadEvent, NewWindowResponse};

fn validated_dashboard(value: &str) -> Result<Url, String> {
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

fn main() {
    let raw = match env::var("WIREGAUGE_DASHBOARD_URL") {
        Ok(v) => v,
        Err(_) => {
            eprintln!("Inicia WireGauge mediante el launcher o 'wiregauge open'.");
            std::process::exit(2)
        }
    };
    let base = match validated_dashboard(&raw) {
        Ok(url) => url,
        Err(e) => { eprintln!("{e}"); std::process::exit(2); }
    };
    tauri::Builder::default()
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
        .run(tauri::generate_context!())
        .expect("No se pudo iniciar la ventana nativa de WireGauge");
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
    #[test] fn restrict_navigation_and_exports() {
        let base = validated_dashboard(GOOD).unwrap();
        assert!(within_dashboard(&base.join("api/state").unwrap(), &base));
        assert!(!within_dashboard(&"http://127.0.0.1:9999/".parse().unwrap(), &base));
        assert!(!within_dashboard(&base.join("../").unwrap(), &base));
        assert_eq!(export_prefix(&base.join("api/export-apps?period=today").unwrap(), &base), Some("wiregauge-aplicaciones"));
        assert_eq!(export_prefix(&base.join("api/state").unwrap(), &base), None);
    }
}
