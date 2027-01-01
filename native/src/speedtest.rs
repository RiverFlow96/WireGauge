//! Explicit, bounded HTTP goodput measurements over the OS's current route.
//! No custom URL, routing changes, file upload, or automatic external traffic.
use serde::Serialize;
use serde_json::Value;
use std::{
    io::Read,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const SERVER: &str = "https://speed.cloudflare.com";
const QUICK_DOWN: &[usize] = &[100_000, 500_000, 1_000_000];
const QUICK_UP: &[usize] = &[50_000, 250_000, 500_000];
const FULL_DOWN: &[usize] = &[250_000, 1_000_000, 4_000_000, 12_000_000];
const FULL_UP: &[usize] = &[100_000, 500_000, 2_000_000, 8_000_000];
const SAMPLE_TARGET: Duration = Duration::from_millis(750);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const RUN_LIMIT: Duration = Duration::from_secs(55);

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode { Quick, Full }
impl Mode {
    fn parse(data: &Value) -> Result<Self, String> {
        if data["confirm"].as_bool() != Some(true) {
            return Err("Confirma el consumo de datos antes de empezar.".into());
        }
        // Fixed destination, fixed budgets. Never accept an arbitrary endpoint or payload.
        if data.as_object().is_none_or(|o| o.len() != 2) {
            return Err("Solicitud de medición inválida.".into());
        }
        match data["mode"].as_str() {
            Some("quick") => Ok(Self::Quick),
            Some("full") => Ok(Self::Full),
            _ => Err("Modo de medición inválido.".into()),
        }
    }
    fn sizes(self) -> (&'static [usize], &'static [usize]) {
        match self { Self::Quick => (QUICK_DOWN, QUICK_UP), Self::Full => (FULL_DOWN, FULL_UP) }
    }
    fn budget(self) -> usize {
        let (down, up) = self.sizes();
        down.iter().chain(up).sum()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct State {
    id: u64,
    phase: &'static str,
    running: bool,
    cancel_requested: bool,
    mode: Option<Mode>,
    pub max_payload_bytes: usize,
    // Scheduled payload, not actual interface usage. A failed request might transmit fewer bytes.
    scheduled_payload_bytes: usize,
    latency_ms: Option<f64>,
    jitter_ms: Option<f64>,
    download_bytes_per_s: Option<f64>,
    upload_bytes_per_s: Option<f64>,
    download_sample_bytes: Option<usize>,
    upload_sample_bytes: Option<usize>,
    error: Option<&'static str>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            id: 0, phase: "idle", running: false, cancel_requested: false, mode: None,
            max_payload_bytes: 0, scheduled_payload_bytes: 0, latency_ms: None, jitter_ms: None,
            download_bytes_per_s: None, upload_bytes_per_s: None, download_sample_bytes: None, upload_sample_bytes: None,
            error: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct SpeedTest {
    inner: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}
impl SpeedTest {
    pub fn status(&self) -> Result<Value, String> {
        let state = self.inner.lock().map_err(|_| "Medición no disponible")?;
        serde_json::to_value(&*state).map_err(|_| "Medición no disponible".into())
    }
    pub fn start(&self, data: &Value) -> Result<Value, String> {
        self.start_with(Mode::parse(data)?, HttpTransport::new(SERVER))
    }
    fn start_with<T: Transport + Send + 'static>(&self, mode: Mode, transport: T) -> Result<Value, String> {
        let mut s = self.inner.lock().map_err(|_| "Medición no disponible")?;
        if s.running { return Err("Ya hay una prueba de velocidad en curso.".into()) }
        let id = s.id.checked_add(1).ok_or("Reinicia el servicio de medición.")?;
        self.cancel.store(false, Ordering::Release);
        *s = State { id, phase: "latency", running: true, mode: Some(mode), max_payload_bytes: mode.budget(),
            ..State::default() };
        let worker = self.clone();
        if thread::Builder::new().name("wiregauge-speedtest".into())
            .spawn(move || worker.run(mode, transport)).is_err() {
            s.running = false;
            s.phase = "failed";
            s.error = Some("No se pudo iniciar la medición.");
            return Err("No se pudo iniciar la medición.".into());
        }
        serde_json::to_value(&*s).map_err(|_| "Medición no disponible".into())
    }
    pub fn cancel(&self, data: &Value) -> Result<Value, String> {
        let mut s = self.inner.lock().map_err(|_| "Medición no disponible")?;
        if data.as_object().is_none_or(|o| o.len() != 1) || data["id"].as_u64() != Some(s.id) {
            return Err("La medición ha cambiado. Actualiza el estado.".into());
        }
        if s.running {
            self.cancel.store(true, Ordering::Release);
            s.cancel_requested = true;
        }
        serde_json::to_value(&*s).map_err(|_| "Medición no disponible".into())
    }
    fn run<T: Transport>(&self, mode: Mode, transport: T) {
        let outcome = self.measure(mode, &transport);
        if let Ok(mut s) = self.inner.lock() {
            s.running = false;
            if self.cancel.load(Ordering::Acquire) {
                s.phase = "cancelled";
            } else if let Err(error) = outcome {
                s.phase = "failed";
                s.error = Some(error);
            } else {
                s.phase = "completed";
            }
        }
    }
    fn check(&self, start: Instant) -> Result<(), &'static str> {
        if self.cancel.load(Ordering::Acquire) { return Err("Medición cancelada."); }
        if start.elapsed() >= RUN_LIMIT { return Err("Se alcanzó el tiempo máximo de medición."); }
        Ok(())
    }
    fn measure<T: Transport>(&self, mode: Mode, transport: &T) -> Result<(), &'static str> {
        let start = Instant::now();
        // Warm the HTTPS connection; then measure five HTTP round trips, not ICMP ping.
        self.check(start)?;
        transport.download(0)?;
        let mut latency = Vec::with_capacity(5);
        for _ in 0..5 {
            self.check(start)?;
            latency.push(transport.download(0)?.as_secs_f64() * 1000.0);
        }
        self.check(start)?;
        let jitter = latency.windows(2).map(|p| (p[1] - p[0]).abs()).sum::<f64>() / 4.0;
        latency.sort_by(f64::total_cmp);
        {
            let mut s = self.inner.lock().map_err(|_| "Medición no disponible")?;
            s.latency_ms = Some(latency[2]);
            s.jitter_ms = Some(jitter);
        }
        let (down, up) = mode.sizes();
        for (phase, sizes) in [("download", down), ("upload", up)] {
            for &size in sizes {
                self.check(start)?;
                {
                    let mut s = self.inner.lock().map_err(|_| "Medición no disponible")?;
                    s.phase = phase;
                    s.scheduled_payload_bytes += size;
                }
                let elapsed = if phase == "download" { transport.download(size)? } else { transport.upload(size)? };
                self.check(start)?;
                let seconds = elapsed.as_secs_f64();
                if seconds <= 0.0 { return Err("La duración de la muestra no es medible."); }
                let rate = size as f64 / seconds;
                if !rate.is_finite() { return Err("La velocidad de la muestra no es medible."); }
                // Latest (largest completed) sample: payload / full HTTPS request duration.
                let mut s = self.inner.lock().map_err(|_| "Medición no disponible")?;
                if phase == "download" {
                    s.download_bytes_per_s = Some(rate); s.download_sample_bytes = Some(size);
                } else {
                    s.upload_bytes_per_s = Some(rate); s.upload_sample_bytes = Some(size);
                }
                if elapsed >= SAMPLE_TARGET { break; }
            }
        }
        Ok(())
    }
}

trait Transport {
    fn download(&self, bytes: usize) -> Result<Duration, &'static str>;
    fn upload(&self, bytes: usize) -> Result<Duration, &'static str>;
}

struct HttpTransport {
    agent: ureq::Agent,
    base: String,
}
impl HttpTransport {
    fn new(base: &str) -> Self {
        Self {
            // Match the existing fixed-service HTTP client: explicit HTTPS destination,
            // no redirect or implicit environment proxy. OS VPN routing remains in effect.
            agent: ureq::AgentBuilder::new().redirects(0).try_proxy_from_env(false)
                .timeout_connect(REQUEST_TIMEOUT).timeout(REQUEST_TIMEOUT).build(),
            base: base.into(),
        }
    }
}
impl Transport for HttpTransport {
    fn download(&self, bytes: usize) -> Result<Duration, &'static str> {
        let url = format!("{}/__down?bytes={bytes}", self.base);
        let start = Instant::now();
        let response = self.agent.get(&url).set("Accept-Encoding", "identity")
            .set("Cache-Control", "no-cache").call().map_err(|_| "No se pudo descargar la muestra HTTPS.")?;
        if response.status() != 200 || response.header("Content-Encoding").is_some_and(|v| v != "identity") {
            return Err("El servidor devolvió una muestra inválida.");
        }
        let mut reader = response.into_reader().take(bytes as u64 + 1);
        let mut buffer = [0u8; 16 * 1024];
        let mut received = 0;
        loop {
            let n = reader.read(&mut buffer).map_err(|_| "Descarga interrumpida o agotó el tiempo.")?;
            if n == 0 { break }
            received += n;
        }
        if received != bytes { return Err("La muestra recibida no coincide con el tamaño solicitado."); }
        Ok(start.elapsed())
    }
    fn upload(&self, bytes: usize) -> Result<Duration, &'static str> {
        let mut payload = vec![0u8; bytes];
        getrandom::fill(&mut payload).map_err(|_| "No se pudo generar la muestra sintética.")?;
        let start = Instant::now();
        let response = self.agent.post(&format!("{}/__up", self.base))
            .set("Content-Type", "application/octet-stream").set("Accept-Encoding", "identity")
            .send_bytes(&payload).map_err(|_| "No se pudo subir la muestra HTTPS.")?;
        if !(200..300).contains(&response.status()) { return Err("El servidor no aceptó la muestra."); }
        let mut body = Vec::new();
        response.into_reader().take(4097).read_to_end(&mut body)
            .map_err(|_| "Respuesta de subida incompleta.")?;
        if body.len() > 4096 { return Err("Respuesta de subida demasiado grande."); }
        Ok(start.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    struct Fake { calls: AtomicUsize, duration: Duration, fail_upload: bool }
    impl Transport for Fake {
        fn download(&self, _: usize) -> Result<Duration, &'static str> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.duration)
        }
        fn upload(&self, _: usize) -> Result<Duration, &'static str> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_upload { Err("upload failed") } else { Ok(self.duration) }
        }
    }
    fn fake(duration: Duration, fail_upload: bool) -> Fake {
        Fake { duration, fail_upload, calls: AtomicUsize::new(0) }
    }
    fn make(mode: Mode) -> SpeedTest {
        let test = SpeedTest::default();
        *test.inner.lock().unwrap() = State { running: true, mode: Some(mode),
            max_payload_bytes: mode.budget(), ..State::default() };
        test
    }
    #[test]
    fn bounded_profiles_only_and_explicit_confirmation() {
        assert_eq!(Mode::Quick.budget(), 2_400_000);
        assert_eq!(Mode::Full.budget(), 27_850_000);
        assert!(Mode::parse(&json!({"mode":"quick"})).is_err());
        assert!(Mode::parse(&json!({"mode":"quick","confirm":true,"url":"http://127.0.0.1"})).is_err());
        assert!(Mode::parse(&json!({"mode":"unknown","confirm":true})).is_err());
    }
    #[test]
    fn rates_are_bytes_and_adapt_to_slow_connections() {
        let t = make(Mode::Quick);
        let f = fake(Duration::from_secs(1), false);
        t.measure(Mode::Quick, &f).unwrap();
        let s = t.inner.lock().unwrap();
        assert_eq!(s.latency_ms, Some(1000.0));
        assert_eq!(s.jitter_ms, Some(0.0));
        assert_eq!(s.download_bytes_per_s, Some(100_000.0));
        assert_eq!(s.upload_bytes_per_s, Some(50_000.0));
        assert_eq!(s.scheduled_payload_bytes, 150_000);
        assert_eq!(f.calls.load(Ordering::SeqCst), 8);
    }
    #[test]
    fn uses_largest_completed_sample_on_fast_connections() {
        let t = make(Mode::Full);
        t.run(Mode::Full, fake(Duration::from_millis(100), false));
        let s = t.inner.lock().unwrap();
        assert_eq!(s.phase, "completed");
        assert_eq!(s.scheduled_payload_bytes, Mode::Full.budget());
        assert_eq!(s.download_bytes_per_s, Some(120_000_000.0));
        assert_eq!(s.upload_bytes_per_s, Some(80_000_000.0));
    }
    #[test]
    fn failure_is_not_a_zero_or_success() {
        let t = make(Mode::Quick);
        t.run(Mode::Quick, fake(Duration::from_secs(1), true));
        let s = t.inner.lock().unwrap();
        assert_eq!(s.phase, "failed");
        assert_eq!(s.upload_bytes_per_s, None);
        assert!(s.download_bytes_per_s.is_some());
    }
    #[test]
    fn cancel_and_duplicate_run_are_guarded() {
        let t = make(Mode::Quick);
        assert!(t.start_with(Mode::Quick, fake(Duration::from_secs(1), false)).is_err());
        assert!(t.cancel(&json!({"id":99})).is_err());
        t.cancel(&json!({"id":0})).unwrap();
        let f = fake(Duration::from_secs(1), false);
        t.run(Mode::Quick, f);
        let s = t.inner.lock().unwrap();
        assert_eq!(s.phase, "cancelled");
        assert_eq!(s.scheduled_payload_bytes, 0);
    }
    #[test]
    fn background_run_is_observable_and_cancellable_without_blocking_api() {
        use std::sync::mpsc;
        struct Waiting {
            started: mpsc::Sender<()>,
            resume: Mutex<mpsc::Receiver<()>>,
        }
        impl Transport for Waiting {
            fn download(&self, _: usize) -> Result<Duration, &'static str> {
                self.started.send(()).unwrap();
                self.resume.lock().unwrap().recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(Duration::from_millis(20))
            }
            fn upload(&self, _: usize) -> Result<Duration, &'static str> {
                panic!("cancelled run must not start upload")
            }
        }
        let t = SpeedTest::default();
        let (started_tx, started_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let state = t.start_with(Mode::Quick, Waiting { started: started_tx, resume: Mutex::new(resume_rx) }).unwrap();
        assert_eq!(state["running"], true);
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(t.status().unwrap()["phase"], "latency");
        assert!(t.start_with(Mode::Full, fake(Duration::from_secs(1), false)).is_err());
        assert_eq!(t.cancel(&json!({"id":state["id"]})).unwrap()["cancel_requested"], true);
        resume_tx.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while t.status().unwrap()["running"] == true {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(t.status().unwrap()["phase"], "cancelled");
    }
    #[test]
    fn http_contract_with_local_fixture() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let worker = thread::spawn(move || {
            let request = server.recv().unwrap();
            assert_eq!(request.url(), "/__down?bytes=16");
            request.respond(tiny_http::Response::from_data(vec![1;16])).unwrap();
            let mut request = server.recv().unwrap();
            assert_eq!(request.url(), "/__up");
            let mut body = Vec::new();
            request.as_reader().read_to_end(&mut body).unwrap();
            assert_eq!(body.len(), 32);
            request.respond(tiny_http::Response::from_string("ok")).unwrap();
            let request = server.recv().unwrap();
            request.respond(tiny_http::Response::from_data(vec![1;2])).unwrap();
        });
        let h = HttpTransport::new(&base);
        assert!(h.download(16).is_ok());
        assert!(h.upload(32).is_ok());
        assert!(h.download(16).is_err());
        worker.join().unwrap();
    }
}
