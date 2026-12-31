//! Native backend process. User data remains local; a Tauri-owned child uses stdin EOF
//! as a lifetime lease and returns a private loopback URL on stdout, never process args.
use fs2::FileExt;
use serde_json::Value;
use std::{env,fs::{self,File,OpenOptions},io::{self,Read,Write},net::{SocketAddr,TcpStream},path::{Path,PathBuf},process::{Command,Stdio},sync::{Arc,Mutex,atomic::Ordering},time::Duration};
use wiregauge_collector::{monitor::Monitor,server::Api,store::Store};
fn data_directory()->Result<PathBuf,String>{
 #[cfg(target_os="windows")]
 let dir=PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("No se encontró LocalAppData")?).join("WireGauge/data");
 #[cfg(not(target_os="windows"))]
 let dir={let base=env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(||env::var_os("HOME").map(|p|PathBuf::from(p).join(".local/share"))).ok_or("No se encontró el directorio de usuario")?;
 ["wiregauge","vigia","flownet"].iter().map(|n|base.join(n)).find(|p|p.exists()).unwrap_or_else(||base.join("wiregauge"))};
 if !dir.is_absolute(){return Err("El directorio local debe ser absoluto.".into())}
 Ok(dir)
}
fn root()->Result<PathBuf,String>{
 let dir=data_directory()?;
 fs::create_dir_all(&dir).map_err(|_|"No se pudo abrir el directorio local")?;
 let st=fs::symlink_metadata(&dir).map_err(|_|"Directorio local inválido")?;
 if !st.is_dir()||st.file_type().is_symlink(){return Err("Directorio local inválido".into())}
 #[cfg(target_os="linux")]{
   use std::os::unix::fs::{PermissionsExt,MetadataExt,OpenOptionsExt};
   let uid=unsafe{libc::geteuid()};
   if st.uid()!=uid{return Err("Directorio no pertenece al usuario".into())}
   let canonical=dir.canonicalize().map_err(|_|"Directorio inválido")?;
   for parent in canonical.ancestors().skip(1){
     let m=fs::symlink_metadata(parent).map_err(|_|"Ancestro de datos inválido")?;
     let sticky_root=m.uid()==0&&m.mode()&0o1000!=0;
     if !m.is_dir()||!(m.uid()==0||m.uid()==uid)||(m.mode()&0o022!=0&&!sticky_root){return Err("Ancestro del directorio local no seguro.".into())}
   }
   let handle=OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY|libc::O_NOFOLLOW|libc::O_CLOEXEC).open(&dir).map_err(|_|"Directorio local inválido")?;
   let opened=handle.metadata().map_err(|_|"Directorio local inválido")?;
   if opened.dev()!=st.dev()||opened.ino()!=st.ino(){return Err("Directorio local modificado".into())}
   handle.set_permissions(fs::Permissions::from_mode(0o700)).map_err(|_|"No se pudieron restringir datos")?;
 }
 Ok(dir)
}
fn lock(dir:&Path)->Result<File,String>{
 let mut opts=OpenOptions::new();opts.create(true).read(true).write(true);
 #[cfg(target_os="linux")]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC);}
 let f=opts.open(dir.join("service.lock")).map_err(|_|"Bloqueo de servicio no disponible")?;
 let info=f.metadata().map_err(|_|"Bloqueo inválido")?;
 if !info.is_file(){return Err("Bloqueo inválido".into())}
 #[cfg(target_os="linux")]{use std::os::unix::fs::MetadataExt;if info.uid()!=unsafe{libc::geteuid()}||info.mode()&0o022!=0||info.nlink()!=1{return Err("Bloqueo de servicio no seguro".into())}}
 f.try_lock_exclusive().map_err(|_|"WireGauge ya está ejecutándose; cierra la instancia anterior.")?;
 #[cfg(target_os="linux")]{use std::os::unix::fs::MetadataExt;let path=fs::symlink_metadata(dir.join("service.lock")).map_err(|_|"Bloqueo modificado")?;if path.dev()!=info.dev()||path.ino()!=info.ino(){return Err("Bloqueo de servicio modificado".into())}}
 Ok(f)
}
struct Session {path:PathBuf}
impl Drop for Session{fn drop(&mut self){let _=fs::remove_file(&self.path);}}
fn publish_session(dir:&Path,api:&Api)->Result<Session,String>{
 let dest=dir.join("session.json");let tmp=dir.join(format!("session-{}.tmp",std::process::id()));
 let mut options=OpenOptions::new();options.create_new(true).write(true);
 #[cfg(target_os="linux")]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600).custom_flags(libc::O_NOFOLLOW);}
 let mut file=options.open(&tmp).map_err(|_|"No se pudo preparar la sesión")?;
 serde_json::to_writer(&mut file,&api.metadata()).map_err(|_|"No se pudo escribir la sesión")?;
 file.sync_all().map_err(|_|"No se pudo escribir la sesión")?;drop(file);
 // Lock is held; stale metadata can be safely replaced, never touch SQLite.
 if let Ok(meta)=fs::symlink_metadata(&dest){
     if !meta.is_file()||meta.file_type().is_symlink(){return Err("Sesión inválida".into())}
     #[cfg(target_os="linux")]{use std::os::unix::fs::MetadataExt;if meta.uid()!=unsafe{libc::geteuid()}||meta.nlink()!=1{return Err("Sesión inválida".into())}}
 }
 fs::rename(&tmp,&dest).map_err(|_|"No se pudo publicar la sesión")?;
 Ok(Session{path:dest})
}
fn parse_url(s:&str)->Option<(SocketAddr,String)>{
 let rest=s.strip_prefix("http://127.0.0.1:")?;
 let(port,token)=rest.split_once('/')?;let token=token.strip_suffix('/')?;
 if token.len()<32||token.len()>128||!token.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return None}
 let port=port.parse::<u16>().ok()?;if port==0{return None}
 Some((SocketAddr::from(([127,0,0,1],port)),token.into()))
}
fn session_target(dir:&Path)->Option<(String,SocketAddr,String)>{
 let path=dir.join("session.json");let meta=fs::symlink_metadata(&path).ok()?;
 if !meta.is_file()||meta.file_type().is_symlink()||meta.len()>4096{return None}
 let mut options=OpenOptions::new();options.read(true);
 #[cfg(target_os="linux")]{use std::os::unix::fs::{OpenOptionsExt,MetadataExt};options.custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC);if meta.uid()!=unsafe{libc::geteuid()}||meta.mode()&0o077!=0||meta.nlink()!=1{return None}}
 let f=options.open(path).ok()?;
 #[cfg(target_os="linux")]{use std::os::unix::fs::MetadataExt;let opened=f.metadata().ok()?;if !opened.is_file()||opened.dev()!=meta.dev()||opened.ino()!=meta.ino()||opened.uid()!=unsafe{libc::geteuid()}||opened.mode()&0o077!=0||opened.nlink()!=1{return None}}
 let mut raw=Vec::new();f.take(4097).read_to_end(&mut raw).ok()?;if raw.len()>4096{return None}
 let d:Value=serde_json::from_slice(&raw).ok()?;let url=d["url"].as_str()?;let(addr,token)=parse_url(url)?;
 Some((url.into(),addr,token))
}
fn session(dir:&Path)->Option<String>{
 let(url,addr,token)=session_target(dir)?;
 let mut conn=TcpStream::connect_timeout(&addr,Duration::from_millis(750)).ok()?;conn.set_read_timeout(Some(Duration::from_millis(750))).ok()?;conn.set_write_timeout(Some(Duration::from_millis(750))).ok()?;
 write!(conn,"GET /{token}/api/health HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\n\r\n").ok()?;
 let mut response=String::new();conn.take(8192).read_to_string(&mut response).ok()?;
 let (head,body)=response.split_once("\r\n\r\n")?;
 if !head.starts_with("HTTP/1.1 200")&&!head.starts_with("HTTP/1.0 200"){return None}
 let d:Value=serde_json::from_str(body).ok()?;
 if d["ok"].as_bool()!=Some(true)||d["version"].as_str()!=Some(env!("CARGO_PKG_VERSION")){return None}
 Some(url)
}
#[cfg(target_os="linux")]
fn waybar()->Result<(),String>{
 use wiregauge_collector::waybar::{from_service,passive_observation,output};
 // Never call root(): a Waybar read must not mkdir, chmod, or open SQLite.
 let service=data_directory().ok().filter(|dir|wiregauge_collector::store::secure_directory(dir,true).is_ok())
   .and_then(|dir|session_target(&dir)).and_then(|(_,addr,token)|from_service(addr,&token));
 let result=match service{Some(obs)=>output(obs,true),None=>output(passive_observation(),false)};
 println!("{}",serde_json::to_string(&result).map_err(|_|"No se pudo generar el módulo Waybar.")?);
 Ok(())
}
fn open_app(dir:&Path)->Result<(),String>{
 let exe=env::current_exe().map_err(|_|"Ruta del ejecutable no disponible")?;
 let desktop=exe.parent().ok_or("Ruta inválida")?.join(if cfg!(target_os="windows"){"wiregauge-desktop.exe"}else{"wiregauge-desktop"});
 if !desktop.is_file(){return Err("No se encontró la ventana Tauri junto al backend.".into())}
 let mut cmd=Command::new(desktop);cmd.env_remove("WIREGAUGE_DASHBOARD_URL");
 if let Some(url)=session(dir){cmd.env("WIREGAUGE_DASHBOARD_URL",url);}
 cmd.stdin(Stdio::null());cmd.spawn().map_err(|_|"No se pudo abrir la ventana nativa")?;Ok(())
}
fn serve(dir:&Path,parent:bool)->Result<(),String>{
 let _lock=lock(dir)?;
 let store=Store::open(&dir.join("traffic.sqlite3"))?;
 let monitor=Arc::new(Mutex::new(Monitor::new(store)));
 let server=Arc::new(tiny_http::Server::http("127.0.0.1:0").map_err(|_|"No se pudo abrir loopback")?);
 let port=server.server_addr().to_ip().ok_or("Puerto local inválido")?.port();
 let api=Arc::new(Api::new(monitor.clone(),port)?);
 let _session=publish_session(dir,&api)?;
 if !parent||cfg!(target_os="linux"){let signal=api.clone();ctrlc::set_handler(move||{signal.stop.store(true,Ordering::Release)}).map_err(|_|"No se pudo iniciar el control del servicio")?;}
 if parent{
   let a=api.clone();std::thread::spawn(move||{let mut byte=[0u8;1];let _=io::stdin().lock().read(&mut byte);a.stop.store(true,Ordering::Release);});
   println!("{}",api.url());io::stdout().flush().map_err(|_|"No se pudo enviar la sesión")?;
 }else{eprintln!("WireGauge servicio local listo.")}
 let sampler=api.clone();let sample_thread=std::thread::spawn(move||{
   while !sampler.stop.load(Ordering::Acquire){
     if let Ok(mut m)=sampler.monitor.lock(){let _=m.sample();}
     sampler.capture.reconcile();
     for _ in 0..10{if sampler.stop.load(Ordering::Acquire){break}std::thread::sleep(Duration::from_millis(100));}
   }
 });
 // A bounded number of request workers serves independent local UI requests. No remote listener.
 for _ in 0..4{let a=api.clone();let s=server.clone();std::thread::spawn(move||a.service(s));}
 while !api.stop.load(Ordering::Acquire){std::thread::sleep(Duration::from_millis(100))}
 let _=api.capture.stop();let _=sample_thread.join();Ok(())
}
fn run()->Result<(),String>{
 let args=env::args().skip(1).collect::<Vec<_>>();
 if args==["--version"]{println!("{}",env!("CARGO_PKG_VERSION"));return Ok(())}
 #[cfg(target_os="linux")]if unsafe{libc::geteuid()}==0{return Err("Ejecuta WireGauge como usuario normal, no root.".into())}
 #[cfg(target_os="linux")]
 match args.as_slice(){
  [action,target,confirm] if action=="update-apply"&&confirm=="--confirm"=>{wiregauge_collector::updater::apply_or_rollback(Some(target),false)?;println!("Intercambio completado; reinicia WireGauge.");return Ok(())},
  [action,confirm] if action=="update-rollback"&&confirm=="--confirm"=>{wiregauge_collector::updater::apply_or_rollback(None,true)?;println!("Rollback completado; reinicia WireGauge.");return Ok(())},
  _=>{}
 }
 #[cfg(target_os="linux")]if args==["waybar"]{return waybar()}
 let dir=root()?;
 match args.as_slice(){
  [x] if x=="serve"=>serve(&dir,false),
  [x] if x=="--parent"=>serve(&dir,true),
  [x] if x=="status"=>{if session(&dir).is_some(){println!("WireGauge activo.");Ok(())}else{Err("WireGauge detenido.".into())}},
  [x] if x=="open"=>open_app(&dir),
  []=>open_app(&dir),
  _=>Err(if cfg!(target_os="linux"){"Uso: wiregauge-backend [open|serve|status|waybar|--version]"}else{"Uso: wiregauge-backend [open|serve|status|--version]"}.into()),
 }
}
fn main(){if let Err(e)=run(){eprintln!("WireGauge: {e}");std::process::exit(1)}}
#[cfg(test)]mod tests{use super::*;#[test]fn local_session_only(){assert!(parse_url("http://127.0.0.1:8080/abcdefghijklmnopqrstuvwxyz_123456789/").is_some());assert!(parse_url("http://127.0.0.1:8080/short/").is_none());assert!(parse_url("http://evil.test:8080/abcdefghijklmnopqrstuvwxyz_123456789/").is_none())}}
