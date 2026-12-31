//! Manual, bounded native operations; no automatic network requests or privileged shell.
use serde_json::{Value,json};
use std::{io::Read,net::IpAddr,path::Path,process::{Command,Stdio},sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};

pub fn proton_available()->bool{cfg!(target_os="linux")&&(Path::new("/usr/bin/protonvpn").is_file()||Path::new("/bin/protonvpn").is_file())}
pub fn proton_connect(data:&Value,busy:&AtomicBool)->Result<Value,String>{
    if !cfg!(target_os="linux"){return Err("El control de Proton CLI no está disponible en Windows.".into())}
    let obj=data.as_object().ok_or("Solicitud VPN inválida")?;
    if obj.keys().any(|k|!["mode","country","paid"].contains(&k.as_str())){return Err("Solicitud VPN inválida".into())}
    let mut args=vec!["connect"];
    match data["mode"].as_str(){
        Some("country")=>{
            let country=data["country"].as_str().filter(|s|s.len()==2&&s.bytes().all(|c|c.is_ascii_uppercase())).ok_or("Código inválido")?;
            if data["paid"].as_bool()!=Some(true){return Err("El plan debe permitir selección de país.".into())}
            args.extend(["--country",country]);
        },
        Some("fastest")if data.get("country").is_none()=>{},
        _=>return Err("Modo VPN inválido".into()),
    }
    if !proton_available(){return Err("Instala Proton VPN CLI e inicia sesión en el cliente oficial.".into())}
    if busy.swap(true,Ordering::AcqRel){return Err("Ya hay una operación Proton en curso.".into())}
    struct Reset<'a>(&'a AtomicBool);impl Drop for Reset<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release)}}
    let _guard=Reset(busy);
    let exe=if Path::new("/usr/bin/protonvpn").is_file(){"/usr/bin/protonvpn"}else{"/bin/protonvpn"};
    let mut child=Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|"Proton no disponible")?;
    let until=Instant::now()+Duration::from_secs(60);
    loop{
        if let Some(status)=child.try_wait().map_err(|_|"Error del cliente oficial")?{
            return if status.success(){Ok(json!({"ok":true,"message":"Proton completó el comando. Verifica el país mediante consulta IP."}))}else{Err("Proton rechazó o no completó la conexión.".into())}
        }
        if Instant::now()>=until{let _=child.kill();let _=child.wait();return Err("Proton no respondió a tiempo.".into())}
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn https_json(url:&str,limit:u64)->Result<Value,String>{
    let agent=ureq::AgentBuilder::new().try_proxy_from_env(false).redirects(0).timeout(Duration::from_secs(8)).build();
    let response=agent.get(url).set("User-Agent","WireGauge").set("Accept","application/json").call().map_err(|_|"Consulta HTTPS no disponible")?;
    let mut data=Vec::new();response.into_reader().take(limit+1).read_to_end(&mut data).map_err(|_|"Respuesta incompleta")?;
    if data.len()as u64>limit{return Err("Respuesta demasiado grande".into())}
    serde_json::from_slice(&data).map_err(|_|"Respuesta inválida".into())
}
fn global(ip:IpAddr)->bool{
    match ip{
        IpAddr::V4(v)=>{let [a,b,_,_]=v.octets();!v.is_private()&&!v.is_loopback()&&!v.is_link_local()&&!v.is_unspecified()&&!v.is_multicast()&&!v.is_broadcast()&&!v.is_documentation()&&a!=0&&a<240&&!(a==100&&(64..=127).contains(&b))&&!(a==198&&(b==18||b==19))&&!(a==192&&b==0)},
        IpAddr::V6(v)=>{let s=v.segments();(s[0]&0xe000)==0x2000&&!(s[0]==0x2001&&s[1]==0xdb8)}
    }
}
pub fn lookup_geo()->Value{
    let checked=crate::store::wall_time();
    let result=(||{
        let d=https_json("https://ipwho.is/?fields=success,ip,country,country_code,city,connection",65536)?;
        if d["success"].as_bool()!=Some(true){return Err("Proveedor no disponible".into())}
        let ip=d["ip"].as_str().and_then(|s|s.parse::<IpAddr>().ok()).filter(|ip|global(*ip)).ok_or("IP pública inválida")?;
        let trim=|v:&Value,n:usize|v.as_str().unwrap_or_default().chars().take(n).collect::<String>();
        let code=d["country_code"].as_str().filter(|s|s.len()==2&&s.bytes().all(|c|c.is_ascii_uppercase())).unwrap_or("");
        Ok::<Value,String>(json!({"ip":ip.to_string(),"code":code,"country":trim(&d["country"],80),"city":trim(&d["city"],80),"isp":trim(&d["connection"]["isp"],180),"checked":checked}))
    })();
    result.unwrap_or_else(|e|json!({"error":e,"checked":checked}))
}
fn semver(v:&str)->Option<(u32,u32,u32)>{
    let v=v.split('.').collect::<Vec<_>>();
    if v.len()!=3||v.iter().any(|s|s.is_empty()||(s.len()>1&&s.starts_with('0'))||!s.bytes().all(|b|b.is_ascii_digit())){return None}
    Some((v[0].parse().ok()?,v[1].parse().ok()?,v[2].parse().ok()?))
}
pub fn update_status()->Value{json!({"current":env!("CARGO_PKG_VERSION"),"status":"idle","message":"Consulta manual de instaladores en GitHub.","available":null,"channel":"https://github.com/RiverFlow96/WireGauge","trusted_key":false,"installer_mode":true})}
pub fn check_update()->Value{
    let mut out=update_status();
    let result=(||{
        let d=https_json("https://api.github.com/repos/RiverFlow96/WireGauge/releases/latest",512*1024)?;
        if d["draft"].as_bool()!=Some(false)||d["prerelease"].as_bool()!=Some(false){return Err("No hay release estable".to_string())}
        let ver=d["tag_name"].as_str().and_then(|s|s.strip_prefix('v')).ok_or("Etiqueta inválida")?;
        if semver(ver).ok_or("Versión inválida")?<=semver(env!("CARGO_PKG_VERSION")).ok_or("Versión local inválida")?{
            out["status"]=json!("current");out["message"]=json!("No hay una versión estable más reciente.");return Ok(());
        }
        let file=if cfg!(target_os="windows"){format!("WireGauge-v{ver}-windows-x86_64-setup.exe")}else{format!("WireGauge-v{ver}-linux-x86_64.AppImage")};
        let url=format!("https://github.com/RiverFlow96/WireGauge/releases/download/v{ver}/{file}");
        let valid=d["assets"].as_array().is_some_and(|a|a.iter().any(|x|x["name"]==file&&x["state"]=="uploaded"&&x["browser_download_url"]==url));
        out["available"]=json!(ver);
        if valid{out["status"]=json!("installer");out["download_url"]=json!(url);out["message"]=json!("Instalador disponible. Descárgalo desde GitHub; comprueba SHA-256. No se ha verificado firma de código.")}
        else{out["status"]=json!("unavailable");out["message"]=json!("No hay instalador de esta plataforma en la release.")}
        Ok::<(),String>(())
    })();
    if let Err(e)=result{out["status"]=json!("unavailable");out["message"]=json!(e)}
    out
}
pub fn gateway_diagnostic(gateway:&str,iface:&str)->Value{
    if !cfg!(target_os="linux"){return json!({"error":"La prueba de gateway vinculada a interfaz no está disponible en Windows."})}
    let Some(ip)=gateway.parse::<IpAddr>().ok().filter(|x|!x.is_unspecified()&&!x.is_multicast())else{return json!({"error":"Gateway inválido"})};
    if iface.is_empty()||iface.len()>64||iface.starts_with('-')||!iface.bytes().all(|b|b.is_ascii_alphanumeric()||b"_.:@-".contains(&b)){return json!({"error":"Interfaz inválida"})}
    let output=Command::new("/usr/bin/ping").args(["-n","-c","3","-W","1","-w","5","-I",iface,&ip.to_string()]).env("LC_ALL","C").stdin(Stdio::null()).output();
    let Ok(output)=output else{return json!({"error":"No se pudo ejecutar ping."})};
    let output=String::from_utf8_lossy(&output.stdout);
    let loss=output.split_whitespace().collect::<Vec<_>>().windows(3).find(|x|x[1]=="packet"&&x[2].starts_with("loss")).and_then(|x|x[0].strip_suffix('%')).and_then(|x|x.parse::<f64>().ok());
    let latency=output.lines().find_map(|line|{let (_,s)=line.split_once(" = ")?;s.split_whitespace().next()?.split('/').nth(1)?.parse::<f64>().ok()});
    match loss{Some(v)=>json!({"gateway":ip.to_string(),"loss_percent":v,"latency_ms":latency,"checked":crate::store::wall_time()}),None=>json!({"error":"No se pudo medir el gateway."})}
}

#[cfg(test)]mod tests{
 use super::*;
 #[test] fn versions_and_ips(){assert!(semver("1.2.3").is_some());assert!(semver("1.02.3").is_none());assert!(!global("192.0.2.1".parse().unwrap()));assert!(!global("100.64.1.1".parse().unwrap()));assert!(global("1.1.1.1".parse().unwrap()));assert!(!global("2001:db8::1".parse().unwrap()));}
 #[test] fn invalid_proton_does_not_spawn(){assert!(proton_connect(&json!({"mode":"country","country":";x","paid":true}),&AtomicBool::new(false)).is_err())}
}
