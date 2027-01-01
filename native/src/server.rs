//! Private loopback HTTP API. Only fixed static routes and JSON commands exist;
//! no generic file access, CORS, shell execution or cross-origin requests.
use crate::{capture::CaptureManager,monitor::Monitor,operations,store::wall_time};
use serde_json::{Value,json};
use std::{io::Read,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},time::Duration};
use tiny_http::{Header,Method,Request,Response,StatusCode};

const MAX_BODY:usize=1_048_576;
const CSP:&str="default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; font-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

// Tokens are fixed-length random secrets; compare all bytes rather than accepting
// a timing-dependent common prefix. Presented lengths are public.
fn secret_eq(presented:&str,expected:&str)->bool{
    presented.len()==expected.len()&&presented.bytes().zip(expected.bytes()).fold(0u8,|acc,(a,b)|acc|(a^b))==0
}
pub struct Api{
 pub monitor:Arc<Mutex<Monitor>>,pub capture:CaptureManager,
 speedtest:crate::speedtest::SpeedTest,
 token:String,capture_token:String,host:String,
 pub stop:AtomicBool,proton_busy:AtomicBool,update:Mutex<Value>,update_busy:AtomicBool,geo_busy:AtomicBool,
 #[cfg(target_os="linux")]source_update:Option<Mutex<crate::updater::DesktopUpdater>>,
}
fn secret()->Result<String,String>{
 let mut bytes=[0u8;32];getrandom::fill(&mut bytes).map_err(|_|"No se pudo crear clave de sesión")?;
 Ok(bytes.iter().map(|b|format!("{b:02x}")).collect())
}
impl Api{
 pub fn new(monitor:Arc<Mutex<Monitor>>,port:u16)->Result<Self,String>{
  Ok(Self{capture:CaptureManager::new(monitor.clone()),monitor,speedtest:Default::default(),token:secret()?,capture_token:secret()?,host:format!("127.0.0.1:{port}"),stop:AtomicBool::new(false),proton_busy:AtomicBool::new(false),update:Mutex::new(operations::update_status()),update_busy:AtomicBool::new(false),geo_busy:AtomicBool::new(false),
   #[cfg(target_os="linux")]source_update:crate::updater::DesktopUpdater::detect().map(Mutex::new)})
 }
 fn update_status(&self)->Result<Value,String>{
   #[cfg(target_os="linux")]if let Some(updater)=&self.source_update{return Ok(updater.lock().map_err(|_|"Actualización no disponible")?.status())}
   Ok(self.update.lock().map_err(|_|"Actualización no disponible")?.clone())
 }
 fn update_check(&self)->Result<Value,String>{
   if self.update_busy.swap(true,Ordering::AcqRel){return Err("Consulta ya en curso".into())}
   struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release)}}let _guard=Reset(&self.update_busy);
   #[cfg(target_os="linux")]if let Some(updater)=&self.source_update{return Ok(updater.lock().map_err(|_|"Actualización no disponible")?.check())}
   let v=operations::check_update();*self.update.lock().map_err(|_|"Actualización no disponible")?=v.clone();Ok(v)
 }
 fn update_stage(&self,data:&Value)->Result<Value,String>{
   #[cfg(target_os="linux")]if let Some(updater)=&self.source_update{
     if self.update_busy.swap(true,Ordering::AcqRel){return Err("Actualización en curso".into())}
     struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release)}}let _guard=Reset(&self.update_busy);
     let target=data["version"].as_str().ok_or("Versión inválida")?;return updater.lock().map_err(|_|"Actualización no disponible")?.stage(target,data["confirm"].as_bool()==Some(true),data["confirm_full"].as_bool()==Some(true))
   }
   let _=data;
   Err("Las versiones instalables se descargan manualmente desde GitHub; no se ejecutan automáticamente.".into())
 }
 pub fn url(&self)->String{format!("http://{}/{}/",self.host,self.token)}
 pub fn metadata(&self)->Value{json!({"url":self.url(),"pid":std::process::id(),"capture_token":self.capture_token})}
 pub fn service(self:Arc<Self>,server:Arc<tiny_http::Server>){
  while !self.stop.load(Ordering::Acquire){
   match server.recv_timeout(Duration::from_millis(250)){Ok(Some(mut req))=>{let reply=self.route(&mut req);reply.send(req)},Ok(None)=>{},Err(_)=>break}
  }
 }
 fn route(&self,req:&mut Request)->Reply{
  let result=self.dispatch(req);
  match result{Ok(r)=>r,Err(e)=>Reply::json(400,json!({"error":e.chars().take(300).collect::<String>()}))}
 }
 fn dispatch(&self,req:&mut Request)->Result<Reply,String>{
  let hosts=header(req,"Host");let origin=header(req,"Origin");let fetchsite=header(req,"Sec-Fetch-Site");
  let expected_origin=format!("http://{}",self.host);
  if req.remote_addr().is_some_and(|a|!a.ip().is_loopback())||hosts.as_slice()!=[self.host.as_str()]||origin.len()>1||origin.first().is_some_and(|v|*v!=expected_origin)||fetchsite.len()>1||fetchsite.iter().any(|v|v.eq_ignore_ascii_case("cross-site")||v.eq_ignore_ascii_case("same-site")){return Ok(Reply::json(403,json!({"error":"Acceso no autorizado"})))}
  let Some((presented,rest))=req.url().strip_prefix('/').and_then(|s|s.split_once('/')) else{return Ok(Reply::json(404,json!({"error":"No encontrado"})))};
  if !secret_eq(presented,&self.token){return Ok(Reply::json(404,json!({"error":"No encontrado"})))}
  let (route,query)=rest.split_once('?').unwrap_or((rest,""));let route=route.to_string();let query=query.to_string();
  let method=req.method().clone();
  if method==Method::Get{
   let wall=wall_time();
   match route.as_str(){
    "api/health"=>Ok(Reply::json(200,json!({"ok":true,"version":env!("CARGO_PKG_VERSION")}))),
    "api/state"=>Ok(Reply::json(200,self.monitor.lock().map_err(|_|"Monitor no disponible")?.state()?)),
    #[cfg(target_os="linux")]
    "api/waybar"=>{
      // The panel never delays sampling or queues behind a busy dashboard.
      let Ok(m)=self.monitor.try_lock()else{return Ok(Reply::json(503,json!({"error":"Monitor ocupado"})))};
      Ok(Reply::json(200,serde_json::to_value(m.waybar_data()?).map_err(|_|"Estado no disponible")?))
    },
    "api/vpn"=>Ok(Reply::json(200,json!({"available":operations::proton_available(),"supported":cfg!(target_os="linux"),"busy":self.proton_busy.load(Ordering::Acquire)}))),
    "api/update"=>Ok(Reply::json(200,self.update_status()?)),
    "api/speedtest"=>Ok(Reply::json(200,self.speedtest.status()?)),
    "api/connections"=>{let(rows,error)=crate::connections::local_connections(300);Ok(Reply::json(200,json!({"rows":rows,"error":error})))},
    "api/apps"|"api/export-apps"=>{let p=param(&query,"period").unwrap_or("today");if !["today","month","all"].contains(&p){return Err("Periodo inválido".into())}
      if cfg!(target_os="windows"){return if route=="api/apps"{Ok(Reply::json(200,json!([])))}else{Err("Atribución de bytes por proceso no disponible en Windows.".into())}}
      let m=self.monitor.lock().map_err(|_|"Monitor no disponible")?;let iface=m.app_interface()?.unwrap_or_default();
      if route=="api/apps"{Ok(Reply::json(200,m.store.apps(&iface,p,wall)?))}else{Ok(Reply::csv(m.store.apps_csv(&iface,p,wall)?,"wiregauge-aplicaciones.csv"))}},
    "api/history"|"api/export"=>{let days=param(&query,"days").unwrap_or("30").parse::<u32>().map_err(|_|"Días inválidos")?.clamp(1,366);
      let m=self.monitor.lock().map_err(|_|"Monitor no disponible")?;let iface=m.selected()?.unwrap_or_default();
      if route=="api/history"{Ok(Reply::json(200,m.store.history(&iface,days,wall)?))}else{Ok(Reply::csv(m.store.traffic_csv(&iface,366,wall)?,"wiregauge-historial.csv"))}},
    ""|"index.html"=>{let cfg=self.monitor.lock().map_err(|_|"Monitor no disponible")?.store.config()?;let mut content=include_str!("../../wiregauge/static/index.html").to_string();
      for (attr,initial,allowed) in [("theme","dark",&["dark","light"][..]),("accent","radar",&["radar","ocean","iris","ember"][..]),("density","comfortable",&["comfortable","compact"][..]),("motion","system",&["system","reduce"][..])]{
          let value=cfg[attr].as_str().filter(|x|allowed.contains(x)).unwrap_or(initial);
          content=content.replace(&format!("data-{attr}=\"{initial}\""),&format!("data-{attr}=\"{value}\""));
      }
      if cfg["startup_animation"].as_bool()==Some(false){content=content.replace("data-startup=\"on\"","data-startup=\"off\"")}
      Ok(Reply::data(200,content.into_bytes(),"text/html; charset=utf-8"))},
    "app.js"=>Ok(Reply::data(200,include_bytes!("../../wiregauge/static/app.js").to_vec(),"text/javascript; charset=utf-8")),
    "style.css"=>Ok(Reply::data(200,include_bytes!("../../wiregauge/static/style.css").to_vec(),"text/css; charset=utf-8")),
    "icon.svg"=>Ok(Reply::data(200,include_bytes!("../../wiregauge/static/icon.svg").to_vec(),"image/svg+xml")),
    "world.json"=>Ok(Reply::data(200,include_bytes!("../../wiregauge/static/world.json").to_vec(),"application/json; charset=utf-8")),
    _=>Ok(Reply::json(404,json!({"error":"No encontrado"}))),
   }
  }else if method==Method::Post{
   let expected=format!("http://{}",self.host);
   let kinds=header(req,"Content-Type");
   if origin.len()>1||origin.first().is_some_and(|o|*o!=expected)||kinds.len()!=1||kinds[0].split(';').next()!=Some("application/json"){return Ok(Reply::json(403,json!({"error":"Origen o contenido no autorizado"})))}
   // Body must have a bounded declared length. Chunked and ambiguous bodies are rejected.
   let lengths=header(req,"Content-Length");
   if lengths.len()!=1||!header(req,"Transfer-Encoding").is_empty(){return Ok(Reply::json(413,json!({"error":"Longitud de solicitud ambigua"})))}
   let declared=lengths[0].parse::<usize>().ok();
   let Some(len)=req.body_length().filter(|n|*n>0&&*n<=MAX_BODY&&Some(*n)==declared)else{return Ok(Reply::json(413,json!({"error":"Payload inválido"})))};
   if route=="api/ingest"{let tokens=header(req,"X-WireGauge-Capture");if tokens.len()!=1||!secret_eq(tokens[0],&self.capture_token){return Ok(Reply::json(403,json!({"error":"Captura no autorizada"})))}}
   let mut body=Vec::with_capacity(len);req.as_reader().take(len as u64).read_to_end(&mut body).map_err(|_|"Payload incompleto")?;
   if body.len()!=len{return Err("Payload incompleto".into())}
   let data:Value=serde_json::from_slice(&body).map_err(|_|"JSON inválido")?;
   if !data.is_object(){return Err("Objeto requerido".into())}
   let result=match route.as_str(){
    "api/config"=>self.monitor.lock().map_err(|_|"Monitor no disponible")?.configure(&data),
    "api/diagnostics"=>{let args={let m=self.monitor.lock().map_err(|_|"Monitor no disponible")?;m.selected()?.and_then(|n|m.net.interfaces.iter().find(|i|i.name==n).and_then(|i|i.gateway.clone()).map(|g|(g,n)))};Ok(args.map(|(g,n)|operations::gateway_diagnostic(&g,&n)).unwrap_or_else(||json!({"error":"No se detectó gateway activo."})))},
    "api/geo"=>{
      let cached={let m=self.monitor.lock().map_err(|_|"Monitor no disponible")?;m.geo["checked"].as_f64().is_some_and(|t|wall_time()-t<60.0).then(||m.geo.clone())};
      if let Some(v)=cached{Ok(v)}else if self.geo_busy.swap(true,Ordering::AcqRel){Err("Consulta IP en curso".into())}else{
        let value=operations::lookup_geo();self.geo_busy.store(false,Ordering::Release);self.monitor.lock().map_err(|_|"Monitor no disponible")?.geo=value.clone();Ok(value)
      }
    },
    "api/vpn/connect"=>operations::proton_connect(&data,&self.proton_busy).map(|v|{if let Ok(mut m)=self.monitor.lock(){m.geo=json!({})}v}),
    "api/capture/start"=>self.capture.start(),
    "api/capture/stop"=>self.capture.stop(),
    "api/ingest"=>{if cfg!(target_os="windows"){Err("Atribución de bytes por proceso no disponible en Windows.".into())}else{self.monitor.lock().map_err(|_|"Monitor no disponible")?.ingest(&data)?;Ok(json!({"ok":true}))}},
    "api/speedtest/start"=>self.speedtest.start(&data),
    "api/speedtest/cancel"=>self.speedtest.cancel(&data),
    "api/update/check"=>self.update_check(),
    "api/update/stage"=>self.update_stage(&data),
    _=>return Ok(Reply::json(404,json!({"error":"No encontrado"}))),
   };
   result.map(|value|Reply::json(200,value))
  }else{Ok(Reply::json(405,json!({"error":"Método no permitido"})))}
 }
}
fn header<'a>(req:&'a Request,name:&str)->Vec<&'a str>{req.headers().iter().filter(|h|h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h|h.value.as_str()).collect()}
fn param<'a>(query:&'a str,name:&str)->Option<&'a str>{query.split('&').filter_map(|s|s.split_once('=')).find(|(k,_)|*k==name).map(|(_,v)|v)}
struct Reply{status:u16,body:Vec<u8>,kind:&'static str,filename:Option<&'static str>}
impl Reply{
 fn data(status:u16,body:Vec<u8>,kind:&'static str)->Self{Self{status,body,kind,filename:None}}
 fn json(status:u16,v:Value)->Self{Self::data(status,serde_json::to_vec(&v).unwrap_or_else(|_|b"{}".to_vec()),"application/json; charset=utf-8")}
 fn csv(body:String,name:&'static str)->Self{Self{status:200,body:body.into_bytes(),kind:"text/csv; charset=utf-8",filename:Some(name)}}
 fn send(self,req:Request){
  let mut response=Response::from_data(self.body).with_status_code(StatusCode(self.status));
  for (name,value) in [("Content-Type",self.kind),("Cache-Control","no-store"),("X-Content-Type-Options","nosniff"),("Referrer-Policy","no-referrer"),("X-Frame-Options","DENY"),("Content-Security-Policy",CSP)]{
      if let Ok(h)=Header::from_bytes(name,value){response.add_header(h)}
  }
  if let Some(name)=self.filename{if let Ok(h)=Header::from_bytes("Content-Disposition",format!("attachment; filename=\"{name}\"")){response.add_header(h)}}
  let _=req.respond(response);
 }
}

#[cfg(test)]mod tests{use super::*;#[test]fn complete_token_matches(){assert!(secret_eq("abc123","abc123"));assert!(!secret_eq("abc123","abc124"));assert!(!secret_eq("abc12","abc123"));assert!(!secret_eq("abc123x","abc123"));}}
