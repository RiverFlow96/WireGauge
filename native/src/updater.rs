//! Linux source-install updater. All network calls are explicit, fixed to the public
//! WireGauge release channel. No execution of downloaded scripts, no credentials, no auto-update.
use crate::store::Result;
use ed25519_dalek::{VerifyingKey,Signature,pkcs8::DecodePublicKey};
use serde::Deserialize;
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,env,ffi::CString,fs::{self,File,OpenOptions},io::{self,Read,Write,Cursor},os::fd::AsRawFd,os::unix::{ffi::OsStrExt,fs::{DirBuilderExt,MetadataExt,OpenOptionsExt,PermissionsExt}},path::{Path,PathBuf},time::{Duration,Instant}};
use fs2::FileExt;
use url::Url;
const REPO:&str="https://github.com/RiverFlow96/WireGauge";
const LATEST:&str="https://api.github.com/repos/RiverFlow96/WireGauge/releases/latest";
const CURRENT:&str=env!("CARGO_PKG_VERSION");
const MAX_BUNDLE:usize=100*1024*1024;
const MAX_EXPANDED:u64=200*1024*1024;
const MAX_META:usize=64*1024;
const MAX_RELEASE_JSON:usize=512*1024;
mod differential;
const REQUIRED:[&str;3]=["wiregauge-backend","wiregauge-desktop","icon.svg"];
fn uid()->u32{unsafe{libc::geteuid()}}
fn fail<T>(text:&str)->Result<T>{Err(text.into())}
fn home()->Result<PathBuf>{env::var_os("HOME").filter(|p|!p.is_empty()).map(PathBuf::from).ok_or("No se encontró el directorio de usuario".into())}
fn base()->Result<PathBuf>{match env::var_os("XDG_DATA_HOME").filter(|p|!p.is_empty()){Some(p)=>Ok(p.into()),None=>Ok(home()?.join(".local/share"))}}
fn cfg_dir()->Result<PathBuf>{match env::var_os("XDG_CONFIG_HOME").filter(|p|!p.is_empty()){Some(p)=>Ok(PathBuf::from(p).join("wiregauge")),None=>Ok(home()?.join(".config/wiregauge"))}}
fn version(s:&str)->Result<[u32;3]>{
    let mut out=[0;3];let parts=s.split('.').collect::<Vec<_>>();
    if parts.len()!=3{return fail("Versión estable inválida.")}
    for (i,p) in parts.iter().enumerate(){
        if p.is_empty()||p.len()>6||p.len()>1&&p.starts_with('0')||!p.bytes().all(|b|b.is_ascii_digit()){return fail("Versión estable inválida.")}
        out[i]=p.parse().map_err(|_|"Versión estable inválida.")?;
    }Ok(out)
}
fn arch()->Result<&'static str>{match env::consts::ARCH{
    "x86_64"=>Ok("x86_64"),"aarch64"=>Ok("aarch64"),_=>fail("Arquitectura no compatible con el canal.")
}}
fn urls(target:&str,machine:&str)->Result<[String;3]>{
    version(target)?;
    let prefix=format!("{REPO}/releases/download/v{target}/wiregauge-linux-{machine}-{target}");
    Ok([format!("{prefix}.json"),format!("{prefix}.sig"),format!("{prefix}.zip")])
}
fn allowed_url(u:&Url,redirect:bool)->bool{
    if u.scheme()!="https"||u.port_or_known_default()!=Some(443)||!u.username().is_empty()||u.password().is_some()||u.fragment().is_some(){return false}
    match u.host_str(){
        Some("api.github.com")=>!redirect&&u.as_str()==LATEST,
        Some("github.com")=>u.path().starts_with("/RiverFlow96/WireGauge/releases/download/")&&u.query().is_none(),
        Some("release-assets.githubusercontent.com"|"objects.githubusercontent.com")=>redirect,
        _=>false
    }
}
fn fetch(address:&str,limit:usize)->Result<Vec<u8>>{
    let mut url=Url::parse(address).map_err(|_|"URL inválida.")?;
    if !allowed_url(&url,false){return fail("URL fuera del canal autorizado.")}
    let agent=ureq::AgentBuilder::new().try_proxy_from_env(false).redirects(0).timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(10)).timeout(Duration::from_secs(90)).build();
    let deadline=Instant::now()+Duration::from_secs(90);
    for hop in 0..=3{
        if Instant::now()>=deadline{return fail("Tiempo de descarga agotado.")}
        let response=match agent.get(url.as_str()).set("User-Agent","WireGauge-Updater").set("Accept",if url.as_str()==LATEST{"application/vnd.github+json"}else{"application/octet-stream"}).call(){
            Ok(r)=>r,Err(ureq::Error::Status(_,r))=>r,Err(_)=>return fail("No se pudo consultar el canal HTTPS.")
        };
        match response.status(){
            200=>{
                if let Some(len)=response.header("Content-Length"){if len.parse::<usize>().ok().is_none_or(|n|n>limit){return fail("Descarga demasiado grande.")}}
                let mut reader=response.into_reader();let mut bytes=Vec::new();let mut buf=[0u8;65536];
                loop{
                    if Instant::now()>=deadline{return fail("Tiempo de descarga agotado.")}
                    let n=reader.read(&mut buf).map_err(|_|"No se pudo leer la descarga.")?;
                    if n==0{break}
                    if bytes.len().checked_add(n).is_none_or(|v|v>limit){return fail("Descarga demasiado grande.")}
                    bytes.extend_from_slice(&buf[..n]);
                }
                return Ok(bytes)
            }
            301|302|303|307|308=>{
                if hop==3||url.host_str()==Some("api.github.com"){return fail("Redirección fuera del canal autorizado.")}
                let next=url.join(response.header("Location").ok_or("Redirección inválida.")?).map_err(|_|"Redirección inválida.")?;
                if !allowed_url(&next,true)||next.host_str()==Some("github.com")&&next.as_str()!=address{return fail("Redirección fuera del canal autorizado.")}
                url=next;
            }
            404=>return fail("No hay publicación disponible en el canal de GitHub."),
            status=>return Err(format!("GitHub respondió HTTP {status}."))
        }
    }fail("Redirección fuera del canal autorizado.")
}
fn private_file(path:&Path,limit:usize)->Result<Vec<u8>>{
    crate::store::secure_directory(path.parent().ok_or("Ruta inválida.")?,false)?;
    let mut file=OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC).open(path).map_err(|_|"Archivo de actualización no disponible.")?;
    let m=file.metadata().map_err(|_|"Archivo de actualización inválido.")?;
    if !m.is_file()||m.uid()!=uid()||m.nlink()!=1||m.mode()&0o022!=0||m.len()==0||m.len()>limit as u64{return fail("Archivo de actualización inválido.")}
    crate::store::same_file(path,&file)?;
    let mut out=Vec::new();(&mut file).take((limit+1) as u64).read_to_end(&mut out).map_err(|_|"Archivo de actualización ilegible.")?;
    if out.len()>limit||out.len()!=m.len() as usize{return fail("Archivo de actualización modificado o demasiado grande.")}crate::store::same_file(path,&file)?;Ok(out)
}
fn key(path:&Path)->Result<VerifyingKey>{
    let bytes=private_file(path,8191).map_err(|_|"Falta una clave pública de confianza instalada por separado.")?;
    let pem=std::str::from_utf8(&bytes).map_err(|_|"Clave pública inválida.")?;
    VerifyingKey::from_public_key_pem(pem).map_err(|_|"Clave pública Ed25519 inválida.".into())
}
fn verify_signature(raw:&[u8],sig:&[u8],key_path:&Path)->Result<()>{
    let k=key(key_path)?;
    let signature=Signature::from_slice(sig).map_err(|_|"Firma digital rechazada.")?;
    k.verify_strict(raw,&signature).map_err(|_|"Firma digital rechazada.".into())
}
#[derive(Debug,Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest{schema:u32,version:String,platform:String,sha256:String,size:usize}
fn manifest(raw:&[u8],target:&str,machine:&str)->Result<Manifest>{
    let m:Manifest=serde_json::from_slice(raw).map_err(|_|"Manifiesto de actualización inválido.")?;
    if m.schema!=1||m.version!=target||m.platform!=format!("linux-{machine}")||m.sha256.len()!=64||!m.sha256.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))||m.size==0||m.size>MAX_BUNDLE{return fail("Manifiesto de actualización inválido.")}
    Ok(m)
}
fn mkdir_private(path:&Path)->Result<()>{
    let mut builder=fs::DirBuilder::new();builder.mode(0o700);
    builder.create(path).map_err(|_|"No se pudo crear el directorio de actualización.".into())
}
fn verify_dir(path:&Path,private:bool)->Result<()>{crate::store::secure_directory(path,private)}
fn write_file(path:&Path,bytes:&[u8])->Result<()>{
    let mut f=OpenOptions::new().create_new(true).write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_CLOEXEC).open(path).map_err(|_|"No se pudo guardar la actualización.")?;
    f.write_all(bytes).and_then(|_|f.sync_all()).map_err(|_|"No se pudo guardar la actualización.".into())
}
fn dir_fd(path:&Path)->Result<File>{
    verify_dir(path,false)?;
    let f=OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY|libc::O_NOFOLLOW|libc::O_CLOEXEC).open(path).map_err(|_|"Directorio de actualización inválido.")?;
    crate::store::same_file(path,&f)?;Ok(f)
}
fn sync_dir(path:&Path)->Result<()>{dir_fd(path)?.sync_all().map_err(|_|"No se pudo sincronizar la actualización.".into())}
fn unpack(archive:&[u8],dest:&Path,m:&Manifest)->Result<()>{
    if archive.len()!=m.size||format!("{:x}",Sha256::digest(archive))!=m.sha256{return fail("Tamaño o SHA-256 incorrectos.")}
    let mut zip=zip::ZipArchive::new(Cursor::new(archive)).map_err(|_|"Archivo de actualización ilegible.")?;
    if zip.len()!=REQUIRED.len(){return fail("El paquete debe contener exactamente los componentes autorizados.")}
    let mut seen=BTreeSet::new();let mut expanded=0u64;
    for i in 0..zip.len(){
        let f=zip.by_index(i).map_err(|_|"Archivo de actualización ilegible o cifrado.")?;
        let name=f.name().map_err(|_|"Nombre ZIP inválido.")?.into_owned();let kind=f.unix_mode().unwrap_or(0)&0o170000;
        if !REQUIRED.contains(&name.as_str())||f.name_raw()!=name.as_bytes()||!seen.insert(name.to_string())||f.is_dir()||!matches!(kind,0|0o100000){return fail("El paquete contiene una ruta, archivo o tipo no autorizado.")}
        if f.size()==0{return fail("Componente vacío en el paquete.")}
        expanded=expanded.checked_add(f.size()).filter(|n|*n<=MAX_EXPANDED).ok_or("Paquete descomprimido demasiado grande.")?;
    }
    mkdir_private(dest)?;
    for i in 0..zip.len(){
        let mut f=zip.by_index(i).map_err(|_|"Archivo de actualización ilegible.")?;let name=f.name().map_err(|_|"Nombre ZIP inválido.")?.into_owned();let size=f.size();
        let mut out=OpenOptions::new().create_new(true).write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_CLOEXEC).open(dest.join(&name)).map_err(|_|"No se pudo extraer el paquete.")?;
        let written=io::copy(&mut (&mut f).take(size+1),&mut out).map_err(|_|"Archivo de actualización corrupto.")?;
        if written!=size{return fail("Tamaño expandido inválido.")}
        out.set_permissions(fs::Permissions::from_mode(if name=="icon.svg"{0o644}else{0o755})).and_then(|_|out.sync_all()).map_err(|_|"No se pudo guardar el archivo.")?;
    }
    sync_dir(dest)
}
fn rename(a:&Path,b:&Path,flags:u32)->Result<()>{
    let a_parent=a.parent().ok_or("Ruta inválida.")?;
    let b_parent=b.parent().ok_or("Ruta inválida.")?;
    let afd=dir_fd(a_parent)?;let bfd=dir_fd(b_parent)?;
    if a_parent==b_parent{let a=afd.metadata().map_err(|_|"Directorio inválido.")?;let b=bfd.metadata().map_err(|_|"Directorio inválido.")?;if a.dev()!=b.dev()||a.ino()!=b.ino(){return fail("Directorio cambiado durante la actualización.")}}
    let x=CString::new(a.file_name().ok_or("Ruta inválida.")?.as_bytes()).map_err(|_|"Ruta inválida.")?;
    let y=CString::new(b.file_name().ok_or("Ruta inválida.")?.as_bytes()).map_err(|_|"Ruta inválida.")?;
    // Parent directory descriptors pin the verified directories; never resolve
    // attacker-controlled absolute paths inside the atomic rename operation.
    if unsafe{libc::renameat2(afd.as_raw_fd(),x.as_ptr(),bfd.as_raw_fd(),y.as_ptr(),flags)}!=0{return fail("No se pudo intercambiar o preparar la instalación atómicamente.")}
    Ok(())
}
fn no_replace(a:&Path,b:&Path)->Result<()>{rename(a,b,libc::RENAME_NOREPLACE)}
fn exchange(a:&Path,b:&Path)->Result<()>{rename(a,b,libc::RENAME_EXCHANGE)}

pub struct SourceUpdater{root:Option<PathBuf>,key:Option<PathBuf>,result:Value,plan:Option<differential::SourcePlan>}
impl SourceUpdater{
    pub fn new()->Self{Self{root:base().ok().map(|p|p.join("wiregauge-updates")),key:cfg_dir().ok().map(|p|p.join("update-public.pem")),result:json!({"status":"idle","message":"Consulta manual del canal estable.","available":null}),plan:None}}
    pub fn enabled()->bool{
        let Ok(expected)=base().and_then(|p|p.join("wiregauge-app/wiregauge-backend").canonicalize().map_err(|_|"Instalación no encontrada".into()))else{return false};
        env::current_exe().ok().and_then(|p|p.canonicalize().ok()).is_some_and(|p|p==expected)
    }
    pub fn status(&self)->Value{
        let mut out=self.result.clone();
        out["current"]=json!(CURRENT);out["channel"]=json!(REPO);out["installer_mode"]=json!(false);
        out["trusted_key"]=json!(self.key.as_deref().is_some_and(|p|key(p).is_ok()));out
    }
    fn check_release(&mut self,release:Value)->Result<()>{self.check_release_for(release,CURRENT,arch()?)}
    fn check_release_for(&mut self,release:Value,current:&str,machine:&str)->Result<()>{
        let target=crate::operations::stable_release_version(&release)?;
        let new=version(target)?>version(current)?;
        let mut installer=crate::operations::installer_release(&release,current,"linux",machine)?;
        let expected=urls(target,machine)?;
        let assets=release["assets"].as_array().ok_or("Publicación inválida.")?;
        let signed=expected.iter().all(|url|assets.iter().any(|a|a["state"]=="uploaded"&&a["browser_download_url"].as_str()==Some(url.as_str())));
        self.plan=None;
        let differential_urls=differential::source_metadata_urls(target,machine)?;
        let delta_present=differential_urls.iter().any(|url|differential::listed(assets,url).is_some());
        if new&&delta_present&&self.key.as_deref().is_some_and(|p|key(p).is_ok()){
            if !differential_urls.iter().all(|url|differential::listed(assets,url).is_some()){return fail("Publicación diferencial incompleta.")}
            let root=self.root.as_ref().ok_or("Almacenamiento local no disponible.")?;
            let dir=root.parent().ok_or("Almacenamiento local no disponible.")?.join("wiregauge-app");
            let plan=differential::plan_source(fetch(&differential_urls[0],MAX_META)?,fetch(&differential_urls[1],4096)?,
                self.key.as_deref().ok_or("Falta clave pública.")?,target,machine,&dir,Some(assets))?;
            self.result=plan.result(target);self.plan=Some(plan);return Ok(())
        }
        if !new{self.result=installer;}
        else if !signed&&!delta_present{
            // Official AppImage is an explicitly manual alternative, never staged
            // as a signed source upgrade. Always disclose the actual release.
            if installer["status"]=="installer"{
                installer["message"]=json!("Hay una nueva versión con AppImage, pero no un paquete fuente firmado. Descarga manualmente y comprueba SHA-256; cierra el servicio anterior antes de abrirla.");
            }else{
                installer["message"]=json!("Hay una versión más reciente, pero no un paquete fuente firmado ni un instalador compatible.");
            }
            self.result=installer;
        }
        else if self.key.as_deref().is_none_or(|p|key(p).is_err()){
            if installer["status"]=="installer"{
                installer["message"]=json!("Falta la clave pública de confianza para actualizar la instalación fuente. Puedes descargar manualmente el AppImage y comprobar SHA-256; cierra el servicio anterior antes de abrirla.");
                self.result=installer;
            }else{self.result=json!({"status":"untrusted","message":"Hay una versión más reciente, pero falta una clave pública de confianza. Descarga bloqueada.","available":target,"latest":target});}
        }
        else{
            let size=differential::listed(assets,&expected[2]);
            self.result=json!({"status":"full_available","mode":"full","message":"No hay paquete diferencial; el ZIP completo requiere confirmación explícita.","available":target,"latest":target,"download_bytes":size,"reuse_bytes":0,"full_required":true});
        }
        Ok(())
    }
    pub fn check(&mut self)->Value{
        self.plan=None;
        if let Err(e)=fetch(LATEST,MAX_RELEASE_JSON).and_then(|bytes|serde_json::from_slice(&bytes).map_err(|_|"Respuesta del canal inválida.".to_string())).and_then(|release|self.check_release(release)){
            self.result=json!({"status":"error","message":e,"available":null,"latest":null});
        }self.status()
    }
    pub fn stage(&mut self,target:&str,confirm:bool,allow_full:bool)->Result<Value>{
        if !confirm||self.result["available"]!=target{return fail("Consulta la versión y confirma la descarga primero.")}
        if self.result["status"]=="available"{
            if version(target)?<=version(CURRENT)?{return fail("No se permiten versiones anteriores.")}
            let plan=self.plan.as_ref().ok_or("Busca actualizaciones de nuevo.")?;
            let root=self.root.as_ref().ok_or("Almacenamiento local no disponible.")?;
            let dir=root.parent().ok_or("Almacenamiento local no disponible.")?.join("wiregauge-app");
            let ready=differential::stage_source(plan,self.key.as_deref().ok_or("Falta clave pública.")?,&dir,root,target,arch()?,allow_full,fetch)?;
            self.result=json!({"status":"staged","mode":"delta","available":target,"latest":target,"message":"Archivos diferenciales verificados y preparados. Todavía no se han instalado.","stage":ready.to_string_lossy()});
            self.plan=None;return Ok(self.status())
        }
        if self.result["status"]!="full_available"||!allow_full{return fail("El paquete completo requiere una confirmación explícita.")}
        if version(target)?<=version(CURRENT)?{return fail("No se permiten versiones anteriores.")}
        let root=self.root.as_ref().ok_or("No se encontró el almacenamiento local.")?;
        let key=self.key.as_ref().ok_or("Falta la clave pública de confianza.")?;
        let machine=arch()?;let [raw_url,sig_url,zip_url]=urls(target,machine)?;
        let raw=fetch(&raw_url,MAX_META)?;let sig=fetch(&sig_url,4096)?;
        // Do not download large asset until its independently-trusted manifest signature passes.
        verify_signature(&raw,&sig,key)?;let m=manifest(&raw,target,machine)?;
        let archive=fetch(&zip_url,m.size)?;
        if !root.exists(){
            verify_dir(root.parent().ok_or("Ruta inválida.")?,false)?;
            let mut builder=fs::DirBuilder::new();builder.mode(0o700).recursive(true);
            builder.create(root).map_err(|_|"No se pudo crear el directorio de actualización.")?;
        }
        verify_dir(root,true)?;
        let work=tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).prefix(".staging-").tempdir_in(root).map_err(|_|"No se pudo crear el directorio temporal.")?;
        write_file(&work.path().join("manifest.json"),&raw)?;write_file(&work.path().join("signature.sig"),&sig)?;write_file(&work.path().join("bundle.zip"),&archive)?;
        unpack(&archive,&work.path().join("app"),&m)?;
        sync_dir(work.path())?;
        let ready=root.join(format!("v{target}"));no_replace(work.path(),&ready)?;sync_dir(root)?;
        self.result=json!({"status":"staged","available":target,"latest":target,"message":"Paquete verificado y preparado. Todavía no se ha instalado.","stage":ready.to_string_lossy()});
        Ok(self.status())
    }
}
pub struct AppImageUpdater{
    root:PathBuf,key:PathBuf,image:PathBuf,result:Value,plan:Option<differential::ImagePlan>,
}
impl AppImageUpdater{
    fn detect()->Option<Self>{
        let image=PathBuf::from(env::var_os("APPIMAGE")?);
        // This only opens an owned, regular executable with AppImage magic.
        // No writes to the currently running AppImage are ever performed.
        differential::open_image(&image).ok()?;
        Some(Self{root:base().ok()?.join("wiregauge-updates"),key:cfg_dir().ok()?.join("update-public.pem"),
            image,result:json!({"status":"idle","message":"Consulta diferencial manual AppImage.","available":null}),plan:None})
    }
    fn status(&self)->Value{
        let mut out=self.result.clone();out["current"]=json!(CURRENT);out["channel"]=json!(REPO);
        out["installer_mode"]=json!(false);out["appimage_mode"]=json!(true);out["trusted_key"]=json!(key(&self.key).is_ok());out
    }
    fn check(&mut self)->Value{
        self.plan=None;
        let outcome=(||{
            let release:Value=serde_json::from_slice(&fetch(LATEST,MAX_RELEASE_JSON)?).map_err(|_|"Respuesta del canal inválida.")?;
            let target=crate::operations::stable_release_version(&release)?;let machine=arch()?;
            let mut installer=crate::operations::installer_release(&release,CURRENT,"linux",machine)?;
            let assets=release["assets"].as_array().ok_or("Publicación inválida.")?;
            if version(target)?<=version(CURRENT)?{self.result=installer;return Ok(())}
            let urls=differential::image_metadata_urls(target,machine)?;
            let present=urls.iter().any(|url|differential::listed(assets,url).is_some());
            if !present||key(&self.key).is_err(){
                installer["message"]=json!(if !present{"La release no incluye bloques diferenciales firmados. Si deseas el AppImage completo, descárgalo manualmente."}else{"Falta la clave pública de confianza instalada por separado. No se descargarán bloques automáticamente."});
                self.result=installer;return Ok(())
            }
            if !urls.iter().all(|url|differential::listed(assets,url).is_some()){return fail("Publicación diferencial AppImage incompleta.")}
            let plan=differential::plan_image(fetch(&urls[0],MAX_META)?,fetch(&urls[1],4096)?,&self.key,target,machine,&self.image,Some(assets))?;
            self.result=plan.result(target);self.plan=Some(plan);Ok(())
        })();
        if let Err(e)=outcome{self.result=json!({"status":"error","message":e,"available":null,"latest":null})}
        self.status()
    }
    fn stage(&mut self,target:&str,confirm:bool,allow_full:bool)->Result<Value>{
        if !confirm||self.result["status"]!="available"||self.result["available"]!=target||version(target)?<=version(CURRENT)?{return fail("Consulta y confirma primero la actualización diferencial.")}
        let plan=self.plan.as_ref().ok_or("Busca actualizaciones de nuevo.")?;
        let(path,sha)=differential::stage_image(plan,&self.key,&self.image,&self.root,target,arch()?,allow_full,fetch)?;
        self.result=json!({"status":"staged","mode":"appimage_delta","available":target,"latest":target,"stage":path.to_string_lossy(),"sha256":sha,
            "message":"AppImage reconstruida y verificada. Cierra WireGauge y abre manualmente la nueva AppImage; la anterior permanece intacta."});
        self.plan=None;Ok(self.status())
    }
}
pub enum DesktopUpdater{Source(SourceUpdater),AppImage(AppImageUpdater)}
impl DesktopUpdater{
    pub fn detect()->Option<Self>{if SourceUpdater::enabled(){Some(Self::Source(SourceUpdater::new()))}else{AppImageUpdater::detect().map(Self::AppImage)}}
    pub fn status(&self)->Value{match self{Self::Source(s)=>s.status(),Self::AppImage(a)=>a.status()}}
    pub fn check(&mut self)->Value{match self{Self::Source(s)=>s.check(),Self::AppImage(a)=>a.check()}}
    pub fn stage(&mut self,target:&str,confirm:bool,allow_full:bool)->Result<Value>{match self{Self::Source(s)=>s.stage(target,confirm,allow_full),Self::AppImage(a)=>a.stage(target,confirm,allow_full)}}
}
fn verify_install(path:&Path)->Result<()>{
    verify_dir(path,false)?;
    for name in REQUIRED{
        let m=path.join(name).symlink_metadata().map_err(|_|"Instalación local no válida.")?;
        if !m.is_file()||m.uid()!=uid()||m.nlink()!=1||m.mode()&0o022!=0||m.len()==0||name!="icon.svg"&&m.mode()&0o111==0{return fail("Instalación local no válida.")}
    }Ok(())
}
fn held_locks(base:&Path)->Result<Vec<(PathBuf,File)>>{
    verify_dir(base,false)?;
    let mut held=Vec::new();
    if !["wiregauge","vigia","flownet"].iter().any(|n|base.join(n).symlink_metadata().is_ok()){
        mkdir_private(&base.join("wiregauge"))?;
    }
    for name in ["wiregauge","vigia","flownet"]{
        let p=base.join(name);
        match p.symlink_metadata(){Ok(_)=>verify_dir(&p,false)?,Err(e) if e.kind()==io::ErrorKind::NotFound=>continue,Err(_)=>return fail("Directorio de datos no válido.")}
        let lock_path=p.join("service.lock");
        let f=OpenOptions::new().create(true).read(true).write(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC).open(&lock_path).map_err(|_|"Bloqueo no disponible.")?;
        let m=f.metadata().map_err(|_|"Bloqueo no disponible.")?;
        if !m.is_file()||m.uid()!=uid()||m.nlink()!=1||m.mode()&0o022!=0{return fail("Bloqueo no válido.")}
        f.try_lock_exclusive().map_err(|_|"Cierra WireGauge y detén el servicio antes de aplicar.")?;crate::store::same_file(&lock_path,&f)?;held.push((lock_path,f));
    }Ok(held)
}
fn swap_verified(target:&str,root:&Path,key_path:&Path,dest:&Path,machine:&str,held:&[(PathBuf,File)])->Result<PathBuf>{
    if version(target)?<=version(CURRENT)?{return fail("No se permiten versiones anteriores.")}
    differential::exact_layout(dest)?;verify_dir(root,true)?;
    let expected=dest.symlink_metadata().map_err(|_|"Instalación local no válida.")?;
    let parent=dest.parent().ok_or("Instalación local inválida.")?;
    let backup=dest.with_file_name("wiregauge-app.rollback");
    if backup.symlink_metadata().is_ok(){return fail("Ya existe una copia de rollback; consérvala fuera de esa ruta antes de actualizar otra vez.")}
    let ready=root.join(format!("v{target}"));verify_dir(&ready,true)?;
    // The staged directory is untrusted. Revalidate signed inputs and every
    // final byte, including bytes reused from the old installation.
    let work=tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).prefix(".wiregauge-update-").tempdir_in(parent).map_err(|_|"No se pudo crear el directorio temporal.")?;
    let app=work.path().join("app");
    if ready.join("files.json").symlink_metadata().is_ok(){
        differential::restage_source(&ready,key_path,target,machine,&app)?;
    }else{
        let raw=private_file(&ready.join("manifest.json"),MAX_META)?;let sig=private_file(&ready.join("signature.sig"),4096)?;
        verify_signature(&raw,&sig,key_path)?;let m=manifest(&raw,target,machine)?;
        let archive=private_file(&ready.join("bundle.zip"),MAX_BUNDLE)?;unpack(&archive,&app,&m)?;
    }
    // Verify again immediately before the only installation-changing operations.
    for (path,f) in held{crate::store::same_file(path,f)?;}
    differential::exact_layout(dest)?;let actual=dest.symlink_metadata().map_err(|_|"Instalación local no válida.")?;
    if expected.dev()!=actual.dev()||expected.ino()!=actual.ino(){return fail("La instalación cambió durante la actualización.")}
    no_replace(&app,&backup)?;
    if let Err(e)=exchange(dest,&backup){
        // This is the freshly created backup name, not a previous installation.
        let _=no_replace(&backup,&app);return Err(e)
    }
    sync_dir(parent).map_err(|_|"Intercambio realizado, pero no se pudo confirmar sincronización. Se conserva la copia anterior.".to_string())?;
    Ok(backup)
}
pub fn apply_or_rollback(target:Option<&str>,rollback:bool)->Result<PathBuf>{
    if !SourceUpdater::enabled(){return fail("Solo se permite actualizar la instalación local de WireGauge.")}
    let base=base()?;let dest=base.join("wiregauge-app");let backup=base.join("wiregauge-app.rollback");
    let held=held_locks(&base)?;
    for (path,f) in &held{crate::store::same_file(path,f)?;}
    if rollback{verify_install(&dest)?;verify_install(&backup)?;exchange(&dest,&backup)?;sync_dir(&base).map_err(|_|"Rollback intercambiado, pero no se pudo confirmar sincronización.".to_string())?;return Ok(backup)}
    swap_verified(target.ok_or("Versión requerida.")?,&base.join("wiregauge-updates"),&cfg_dir()?.join("update-public.pem"),&dest,arch()?,&held)
}

#[cfg(test)]mod tests{
    use super::*;
    use ed25519_dalek::{Signer,SigningKey,pkcs8::EncodePublicKey};
    fn fixture_zip(entries:&[&str])->Vec<u8>{
        let mut z=zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in entries{z.start_file(*name,zip::write::SimpleFileOptions::default()).unwrap();z.write_all(name.as_bytes()).unwrap()}
        z.finish().unwrap().into_inner()
    }
    fn fixture_manifest(archive:&[u8],target:&str)->Vec<u8>{serde_json::to_vec(&json!({"schema":1,"version":target,"platform":"linux-x86_64","sha256":format!("{:x}",Sha256::digest(archive)),"size":archive.len()})).unwrap()}
    fn fixture_sign(raw:&[u8],key_path:&Path)->Vec<u8>{
        // A fresh ephemeral test key is created in RAM and never persisted or distributed.
        let mut bytes=[0u8;32];getrandom::fill(&mut bytes).unwrap();let s=SigningKey::from_bytes(&bytes);bytes.fill(0);
        write_file(key_path,s.verifying_key().to_public_key_pem(Default::default()).unwrap().as_bytes()).unwrap();
        s.sign(raw).to_bytes().to_vec()
    }
    #[test]fn source_updater_reports_newer_manual_installer_without_trusting_it(){
        let mut u=SourceUpdater{root:None,key:None,result:json!({}),plan:None};
        let prefix=format!("{REPO}/releases/download/v0.5.0");
        let release=json!({"draft":false,"prerelease":false,"tag_name":"v0.5.0","assets":[
            {"name":"WireGauge-v0.5.0-linux-x86_64.AppImage","state":"uploaded","browser_download_url":format!("{prefix}/WireGauge-v0.5.0-linux-x86_64.AppImage"),"size":100},
            {"name":"SHA256SUMS","state":"uploaded","browser_download_url":format!("{prefix}/SHA256SUMS"),"size":213}
        ]});
        u.check_release_for(release.clone(),"0.4.0","x86_64").unwrap();
        let s=u.status();assert_eq!(s["latest"],"0.5.0");assert_eq!(s["status"],"installer");
        assert_eq!(s["installer_mode"],false);assert_eq!(s["trusted_key"],false);
        assert!(u.stage("0.5.0",true,false).is_err(),"manual installer must not be staged");
        u.check_release_for(release,"0.5.0","x86_64").unwrap();
        assert_eq!(u.status()["latest"],"0.5.0");assert_eq!(u.status()["status"],"current");
    }
    #[test]fn strict_versions_redirects(){
        for v in ["0.1","01.2.3","1.2.3-dev","../../1.0.0"]{assert!(version(v).is_err())}
        assert_eq!(version("3.10.0").unwrap(),[3,10,0]);
        for s in ["http://github.com/RiverFlow96/WireGauge/releases/download/v1/a","https://github.com.evil.example/RiverFlow96/WireGauge/releases/download/v1/a","https://user@github.com/RiverFlow96/WireGauge/releases/download/v1/a","https://github.com/RiverFlow96/WireGauge/releases/download/v1/a?secret","https://evil.example/"]{assert!(!allowed_url(&Url::parse(s).unwrap(),true))}
        assert!(allowed_url(&Url::parse(LATEST).unwrap(),false));assert!(allowed_url(&Url::parse("https://release-assets.githubusercontent.com/blob?signed=value").unwrap(),true));
    }
    #[test]fn signature_manifest_archive_and_reject_paths(){
        let temp=tempfile::tempdir().unwrap();let pubkey=temp.path().join("key.pem");let zip=fixture_zip(&REQUIRED);let target="99.0.0";let raw=fixture_manifest(&zip,target);let sig=fixture_sign(&raw,&pubkey);
        verify_signature(&raw,&sig,&pubkey).unwrap();assert!(verify_signature(b"tampered",&sig,&pubkey).is_err());
        let m=manifest(&raw,target,"x86_64").unwrap();unpack(&zip,&temp.path().join("installed"),&m).unwrap();
        assert_eq!(fs::read(temp.path().join("installed/wiregauge-backend")).unwrap(),b"wiregauge-backend");assert!(unpack(&zip[..zip.len()-1],&temp.path().join("bad"),&m).is_err());
        let bad=fixture_zip(&["wiregauge-backend","wiregauge-desktop","../icon.svg"]);let badm=manifest(&fixture_manifest(&bad,target),target,"x86_64").unwrap();assert!(unpack(&bad,&temp.path().join("escape"),&badm).is_err());assert!(!temp.path().join("escape").exists());
    }
    #[test]fn swap_and_rollback_on_fixture_no_service(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path().join("updates");mkdir_private(&root).unwrap();let target="99.0.0";let staged=root.join(format!("v{target}"));mkdir_private(&staged).unwrap();
        let key=temp.path().join("pub.pem");let archive=fixture_zip(&REQUIRED);let raw=fixture_manifest(&archive,target);let sig=fixture_sign(&raw,&key);
        write_file(&staged.join("manifest.json"),&raw).unwrap();write_file(&staged.join("signature.sig"),&sig).unwrap();write_file(&staged.join("bundle.zip"),&archive).unwrap();
        let cached=staged.join("app");unpack(&archive,&cached,&manifest(&raw,target,"x86_64").unwrap()).unwrap();
        fs::write(cached.join("wiregauge-backend"),b"tampered extracted copy").unwrap();
        let dest=temp.path().join("wiregauge-app");mkdir_private(&dest).unwrap();for file in REQUIRED{write_file(&dest.join(file),b"old").unwrap();fs::set_permissions(dest.join(file),fs::Permissions::from_mode(if file=="icon.svg"{0o644}else{0o755})).unwrap();}
        let backup=swap_verified(target,&root,&key,&dest,"x86_64",&[]).unwrap();
        assert_eq!(fs::read(dest.join("wiregauge-backend")).unwrap(),b"wiregauge-backend");assert_eq!(fs::read(backup.join("wiregauge-backend")).unwrap(),b"old");
        assert!(swap_verified(target,&root,&key,&dest,"x86_64",&[]).is_err());
        exchange(&dest,&backup).unwrap();assert_eq!(fs::read(dest.join("wiregauge-backend")).unwrap(),b"old");
    }
    #[test]fn refuses_replaced_key_symlink_hardlink_and_bad_zip_types(){
        use std::os::unix::fs::symlink;
        let temp=tempfile::tempdir().unwrap();let p=temp.path().join("key.pem");let bytes=b"test-manifest";let sig=fixture_sign(bytes,&p);
        let link=temp.path().join("link.pem");symlink(&p,&link).unwrap();
        assert!(verify_signature(bytes,&sig,&link).is_err());fs::remove_file(&link).unwrap();
        fs::hard_link(&p,&link).unwrap();assert!(verify_signature(bytes,&sig,&p).is_err());fs::remove_file(&link).unwrap();
        fs::set_permissions(&p,fs::Permissions::from_mode(0o666)).unwrap();assert!(verify_signature(bytes,&sig,&p).is_err());
        let mut writer=zip::ZipWriter::new(Cursor::new(Vec::new()));
        for n in ["wiregauge-backend","wiregauge-desktop"]{writer.start_file(n,zip::write::SimpleFileOptions::default()).unwrap();writer.write_all(b"file").unwrap();}
        writer.add_symlink("icon.svg","/tmp/victim",zip::write::SimpleFileOptions::default()).unwrap();
        let bad=writer.finish().unwrap().into_inner();
        let m=manifest(&fixture_manifest(&bad,"99.0.0"),"99.0.0","x86_64").unwrap();
        assert!(unpack(&bad,&temp.path().join("symlink"),&m).is_err());
        let mut dup=fixture_zip(&REQUIRED);let needle=b"wiregauge-desktop";let replacement=b"wiregauge-backend";assert_eq!(needle.len(),replacement.len());
        let mut i=0;while i+needle.len()<=dup.len(){if &dup[i..i+needle.len()]==needle{dup[i..i+needle.len()].copy_from_slice(replacement);i+=needle.len()}else{i+=1}}
        let m=manifest(&fixture_manifest(&dup,"99.0.0"),"99.0.0","x86_64").unwrap();
        assert!(unpack(&dup,&temp.path().join("duplicate"),&m).is_err());
    }
    #[test]fn refuses_running_service_lock(){
        let temp=tempfile::tempdir().unwrap();let d=temp.path().join("vigia");mkdir_private(&d).unwrap();
        let f=OpenOptions::new().create_new(true).write(true).mode(0o600).open(d.join("service.lock")).unwrap();f.try_lock_exclusive().unwrap();
        assert!(held_locks(temp.path()).is_err());assert!(!temp.path().join("wiregauge").exists());
    }
}
