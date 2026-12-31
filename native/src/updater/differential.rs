//! Signed differential manifests. Only fixed application components and
//! content-addressed blocks from this release channel can be downloaded.
use super::*;
use std::collections::{BTreeMap,HashMap};
use std::io::{Seek,SeekFrom};

#[derive(Clone,Debug,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct FileSpec{pub name:String,pub size:usize,pub sha256:String}
#[derive(Clone,Debug,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct SourceManifest{
    schema:u32,kind:String,version:String,platform:String,
    pub files:Vec<FileSpec>,remove:Vec<String>,
}
fn hash(bytes:&[u8])->String{format!("{:x}",Sha256::digest(bytes))}
fn digest_valid(s:&str)->bool{s.len()==64&&s.bytes().all(|c|c.is_ascii_digit()||matches!(c,b'a'..=b'f'))}
fn exact(bytes:&[u8],size:usize,sha:&str)->Result<()>{
    if bytes.len()!=size||hash(bytes)!=sha{return fail("Tamaño o SHA-256 de componente incorrectos.")}
    Ok(())
}
pub(super) fn prefix(target:&str,machine:&str)->Result<String>{
    version(target)?;if !matches!(machine,"x86_64"|"aarch64"){return fail("Arquitectura no compatible.")}
    Ok(format!("{REPO}/releases/download/v{target}/wiregauge-linux-{machine}-{target}"))
}
pub(super) fn source_metadata_urls(target:&str,machine:&str)->Result<[String;2]>{
    let p=prefix(target,machine)?;Ok([format!("{p}.files.json"),format!("{p}.files.sig")])
}
fn source_url(target:&str,machine:&str,name:&str)->Result<String>{
    if !REQUIRED.contains(&name){return fail("Componente no autorizado.")}
    Ok(format!("{}.file.{name}",prefix(target,machine)?))
}
pub(super) fn listed(assets:&[Value],url:&str)->Option<u64>{
    let name=url.rsplit('/').next()?;
    assets.iter().find(|a|a["name"]==name&&a["browser_download_url"]==url&&a["state"]=="uploaded")
        .and_then(|a|a["size"].as_u64()).filter(|n|*n>0)
}
pub(super) fn source_manifest(raw:&[u8],target:&str,machine:&str)->Result<SourceManifest>{
    if raw.len()>MAX_META{return fail("Manifiesto diferencial demasiado grande.")}
    let m:SourceManifest=serde_json::from_slice(raw).map_err(|_|"Manifiesto diferencial inválido.")?;
    // v2 understands only today's exact managed layout. No extra paths or
    // deletions are permitted; a future layout requires a new explicit schema.
    if m.schema!=2||m.kind!="source"||m.version!=target||m.platform!=format!("linux-{machine}")||!m.remove.is_empty()||m.files.len()!=REQUIRED.len(){return fail("Manifiesto diferencial inválido.")}
    let mut names=BTreeSet::new();let mut total=0u64;
    for f in &m.files{
        if !REQUIRED.contains(&f.name.as_str())||!names.insert(&f.name)||!digest_valid(&f.sha256)||f.size==0{return fail("Componente diferencial inválido.")}
        total=total.checked_add(f.size as u64).filter(|n|*n<=MAX_EXPANDED).ok_or("Paquete diferencial demasiado grande.")?;
    }
    Ok(m)
}
pub(super) fn exact_layout(dir:&Path)->Result<()>{
    verify_install(dir)?;
    let mut names=BTreeSet::new();
    for entry in fs::read_dir(dir).map_err(|_|"Instalación local no válida.")?{
        let entry=entry.map_err(|_|"Instalación local no válida.")?;
        let name=entry.file_name().into_string().map_err(|_|"Archivo local no administrado.")?;
        if !REQUIRED.contains(&name.as_str()){return fail("La instalación contiene archivos no administrados. No se eliminarán.")}
        names.insert(name);
    }
    if names.len()!=REQUIRED.len(){return fail("Instalación local no válida.")}
    Ok(())
}
fn baseline(dir:&Path)->Result<BTreeMap<String,(usize,String)>>{
    exact_layout(dir)?;
    let mut out=BTreeMap::new();let mut total=0usize;
    for name in REQUIRED{
        let bytes=private_file(&dir.join(name),MAX_EXPANDED as usize)?;
        total=total.checked_add(bytes.len()).filter(|n|*n<=MAX_EXPANDED as usize).ok_or("Instalación demasiado grande.")?;
        out.insert(name.into(),(bytes.len(),hash(&bytes)));
    }
    Ok(out)
}
#[derive(Clone)]
pub(super) struct SourcePlan{
    raw:Vec<u8>,signature:Vec<u8>,manifest:SourceManifest,base:BTreeMap<String,(usize,String)>,
    changed:Vec<String>,pub download:usize,pub total:usize,
}
impl SourcePlan{
    pub fn result(&self,target:&str)->Value{
        json!({"status":"available","mode":"delta","available":target,"latest":target,
            "message":"Actualización diferencial verificada. Solo se descargarán los archivos que hayan cambiado.",
            "download_bytes":self.download,"reuse_bytes":self.total-self.download,"changed_files":self.changed,
            "full_required":self.download==self.total})
    }
}
pub(super) fn plan_source(raw:Vec<u8>,sig:Vec<u8>,key:&Path,target:&str,machine:&str,dir:&Path,assets:Option<&[Value]>)->Result<SourcePlan>{
    verify_signature(&raw,&sig,key)?;let m=source_manifest(&raw,target,machine)?;
    let base=baseline(dir)?;let mut changed=Vec::new();let mut total=0;let mut download=0;
    for f in &m.files{
        if let Some(assets)=assets{
            if listed(assets,&source_url(target,machine,&f.name)?)!=Some(f.size as u64){return fail("Publicación diferencial incompleta.")}
        }
        total+=f.size;
        if base.get(&f.name)!=Some(&(f.size,f.sha256.clone())){changed.push(f.name.clone());download+=f.size}
    }
    Ok(SourcePlan{raw,signature:sig,manifest:m,base,changed,download,total})
}
pub(super) fn ensure_root(root:&Path)->Result<()>{
    if !root.exists(){
        verify_dir(root.parent().ok_or("Ruta inválida.")?,false)?;
        let mut builder=fs::DirBuilder::new();builder.mode(0o700).recursive(true);
        builder.create(root).map_err(|_|"No se pudo crear el directorio de actualización.")?;
    }
    verify_dir(root,true)
}
fn executable_file(dest:&Path,name:&str,bytes:&[u8])->Result<()>{
    let mut f=OpenOptions::new().create_new(true).write(true).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW|libc::O_CLOEXEC).open(dest.join(name)).map_err(|_|"No se pudo preparar componente.")?;
    f.write_all(bytes).and_then(|_|f.set_permissions(fs::Permissions::from_mode(if name=="icon.svg"{0o644}else{0o755})))
        .and_then(|_|f.sync_all()).map_err(|_|"No se pudo guardar componente.".into())
}
pub(super) fn stage_source(plan:&SourcePlan,key:&Path,dir:&Path,root:&Path,target:&str,machine:&str,allow_full:bool,mut download:impl FnMut(&str,usize)->Result<Vec<u8>>)->Result<PathBuf>{
    if plan.download==plan.total&&!allow_full{return fail("Todos los archivos cambiaron. Confirma la descarga completa explícitamente.")}
    verify_signature(&plan.raw,&plan.signature,key)?;
    if source_manifest(&plan.raw,target,machine)?!=plan.manifest{return fail("Manifiesto diferencial cambiado.")}
    if baseline(dir)?!=plan.base{return fail("La instalación cambió desde la consulta. Busca actualizaciones de nuevo.")}
    ensure_root(root)?;
    let work=tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).prefix(".staging-files-").tempdir_in(root).map_err(|_|"No se pudo preparar la actualización.")?;
    let app=work.path().join("app");mkdir_private(&app)?;
    for f in &plan.manifest.files{
        let bytes=if plan.changed.contains(&f.name){download(&source_url(target,machine,&f.name)?,f.size)?}
            else{private_file(&dir.join(&f.name),f.size)?};
        exact(&bytes,f.size,&f.sha256)?;
        executable_file(&app,&f.name,&bytes)?;
    }
    sync_dir(&app)?;
    write_file(&work.path().join("files.json"),&plan.raw)?;
    write_file(&work.path().join("files.sig"),&plan.signature)?;
    sync_dir(work.path())?;
    let ready=root.join(format!("v{target}"));no_replace(work.path(),&ready)?;sync_dir(root)?;Ok(ready)
}
/// Copy from a staged directory only after independently revalidating its
/// signature and every final byte, before the atomic installation swap.
pub(super) fn restage_source(ready:&Path,key:&Path,target:&str,machine:&str,dest:&Path)->Result<()>{
    let raw=private_file(&ready.join("files.json"),MAX_META)?;
    let sig=private_file(&ready.join("files.sig"),4096)?;
    verify_signature(&raw,&sig,key)?;let m=source_manifest(&raw,target,machine)?;
    let staged=ready.join("app");exact_layout(&staged)?;mkdir_private(dest)?;
    for f in &m.files{
        let bytes=private_file(&staged.join(&f.name),f.size)?;exact(&bytes,f.size,&f.sha256)?;
        executable_file(dest,&f.name,&bytes)?;
    }
    sync_dir(dest)
}

#[cfg(test)]
mod tests{
    use super::*;
    use ed25519_dalek::{Signer,SigningKey,pkcs8::EncodePublicKey};
    fn signed(raw:&[u8],dir:&Path)->(PathBuf,Vec<u8>){
        let mut bytes=[0u8;32];getrandom::fill(&mut bytes).unwrap();
        let s=SigningKey::from_bytes(&bytes);bytes.fill(0);
        let key=dir.join("pub.pem");write_file(&key,s.verifying_key().to_public_key_pem(Default::default()).unwrap().as_bytes()).unwrap();
        (key,s.sign(raw).to_bytes().to_vec())
    }
    fn existing(dir:&Path){
        mkdir_private(dir).unwrap();
        for name in REQUIRED{executable_file(dir,name,name.as_bytes()).unwrap()}
    }
    fn fixture_manifest()->Vec<u8>{
        let files=REQUIRED.iter().map(|name|{
            let bytes=if *name=="wiregauge-backend"{b"changed".as_slice()}else{name.as_bytes()};
            json!({"name":name,"size":bytes.len(),"sha256":hash(bytes)})
        }).collect::<Vec<_>>();
        serde_json::to_vec(&json!({"schema":2,"kind":"source","version":"99.0.0","platform":"linux-x86_64","files":files,"remove":[]})).unwrap()
    }
    #[test]fn only_changed_file_downloaded_and_final_swap_verified(){
        let temp=tempfile::tempdir().unwrap();let dest=temp.path().join("wiregauge-app");
        existing(&dest);let root=temp.path().join("updates");
        let raw=fixture_manifest();let(key,sig)=signed(&raw,temp.path());
        let p=plan_source(raw,sig,&key,"99.0.0","x86_64",&dest,None).unwrap();
        assert_eq!(p.changed,["wiregauge-backend"]);assert_eq!(p.download,7);
        let mut urls=Vec::new();let ready=stage_source(&p,&key,&dest,&root,"99.0.0","x86_64",false,|url,size|{
            urls.push((url.to_string(),size));Ok(b"changed".to_vec())
        }).unwrap();
        assert_eq!(urls.len(),1);assert!(urls[0].0.ends_with(".file.wiregauge-backend"));
        assert_eq!(fs::read(ready.join("app/wiregauge-desktop")).unwrap(),b"wiregauge-desktop");
        let rollback=swap_verified("99.0.0",&root,&key,&dest,"x86_64",&[]).unwrap();
        assert_eq!(fs::read(dest.join("wiregauge-backend")).unwrap(),b"changed");
        assert_eq!(fs::read(rollback.join("wiregauge-backend")).unwrap(),b"wiregauge-backend");
    }
    #[test]fn all_source_files_changed_requires_explicit_full_consent(){
        let temp=tempfile::tempdir().unwrap();let dest=temp.path().join("wiregauge-app");existing(&dest);
        for n in REQUIRED{fs::write(dest.join(n),b"old").unwrap();}
        let raw=fixture_manifest();let(key,sig)=signed(&raw,temp.path());
        let p=plan_source(raw,sig,&key,"99.0.0","x86_64",&dest,None).unwrap();
        assert_eq!(p.download,p.total);assert_eq!(p.changed.len(),3);assert_eq!(p.result("99.0.0")["full_required"],true);
        assert!(stage_source(&p,&key,&dest,&temp.path().join("updates"),"99.0.0","x86_64",false,|_,_|panic!("must not download")).is_err());
        let mut fetched=0;
        stage_source(&p,&key,&dest,&temp.path().join("updates"),"99.0.0","x86_64",true,|url,_|{
            fetched+=1;
            if url.ends_with(".file.wiregauge-backend"){Ok(b"changed".to_vec())}
            else{Ok(url.rsplit(".file.").next().unwrap().as_bytes().to_vec())}
        }).unwrap();
        assert_eq!(fetched,3);
    }
    #[test]fn tampered_base_stage_and_manifest_fail_closed(){
        let temp=tempfile::tempdir().unwrap();let dest=temp.path().join("wiregauge-app");existing(&dest);
        let root=temp.path().join("updates");let raw=fixture_manifest();let(key,sig)=signed(&raw,temp.path());
        let p=plan_source(raw.clone(),sig.clone(),&key,"99.0.0","x86_64",&dest,None).unwrap();
        assert!(plan_source(b"tampered".to_vec(),sig,&key,"99.0.0","x86_64",&dest,None).is_err());
        fs::write(dest.join("icon.svg"),b"mutated").unwrap();
        assert!(stage_source(&p,&key,&dest,&root,"99.0.0","x86_64",false,|_,_|panic!("must not download")).is_err());
        fs::write(dest.join("icon.svg"),b"icon.svg").unwrap();
        assert!(stage_source(&p,&key,&dest,&root,"99.0.0","x86_64",false,|_,_|Ok(b"bad".to_vec())).is_err());
        let ready=stage_source(&p,&key,&dest,&root,"99.0.0","x86_64",false,|_,_|Ok(b"changed".to_vec())).unwrap();
        fs::write(ready.join("app/icon.svg"),b"tampered").unwrap();
        assert!(swap_verified("99.0.0",&root,&key,&dest,"x86_64",&[]).is_err());
        assert_eq!(fs::read(dest.join("wiregauge-backend")).unwrap(),b"wiregauge-backend");
        let mut m:Value=serde_json::from_slice(&raw).unwrap();m["remove"]=json!(["traffic.sqlite3"]);
        assert!(source_manifest(&serde_json::to_vec(&m).unwrap(),"99.0.0","x86_64").is_err());
        m["remove"]=json!([]);m["files"][0]["name"]=json!("../victim");
        assert!(source_manifest(&serde_json::to_vec(&m).unwrap(),"99.0.0","x86_64").is_err());
        fs::write(dest.join("personal.txt"),b"keep").unwrap();
        assert!(baseline(&dest).is_err());
        assert_eq!(fs::read(dest.join("personal.txt")).unwrap(),b"keep");
    }
}

const BLOCK:usize=1024*1024;
#[derive(Clone,Debug,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct ImageBlock{size:usize,sha256:String}
#[derive(Clone,Debug,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct ImageManifest{
    schema:u32,kind:String,version:String,platform:String,size:usize,sha256:String,block_size:usize,blocks:Vec<ImageBlock>,
}
pub(super) fn image_metadata_urls(target:&str,machine:&str)->Result<[String;2]>{
    let p=prefix(target,machine)?;Ok([format!("{p}.appimage.blocks.json"),format!("{p}.appimage.blocks.sig")])
}
fn block_url(target:&str,machine:&str,digest:&str)->Result<String>{
    if !digest_valid(digest){return fail("Hash de bloque inválido.")}
    Ok(format!("{}.chunk.{digest}",prefix(target,machine)?))
}
fn image_manifest(raw:&[u8],target:&str,machine:&str)->Result<ImageManifest>{
    if raw.len()>MAX_META{return fail("Manifiesto AppImage demasiado grande.")}
    let m:ImageManifest=serde_json::from_slice(raw).map_err(|_|"Manifiesto AppImage inválido.")?;
    if m.schema!=2||m.kind!="appimage"||m.version!=target||m.platform!=format!("linux-{machine}")||
        m.block_size!=BLOCK||!(12..=MAX_EXPANDED as usize).contains(&m.size)||!digest_valid(&m.sha256)||
        m.blocks.len()!=m.size.div_ceil(BLOCK){return fail("Manifiesto AppImage inválido.")}
    let mut sizes=HashMap::new();
    for(i,b)in m.blocks.iter().enumerate(){
        let expected=if i+1==m.blocks.len(){m.size-i*BLOCK}else{BLOCK};
        if b.size!=expected||!digest_valid(&b.sha256)||sizes.insert(&b.sha256,b.size).is_some_and(|old|old!=b.size){return fail("Bloque AppImage inválido.")}
    }
    Ok(m)
}
fn appimage_magic(bytes:&[u8])->bool{bytes.starts_with(b"\x7fELF")&&bytes.get(8..11)==Some(b"AI\x02")}
pub(super) fn open_image(path:&Path)->Result<File>{
    if !path.is_absolute(){return fail("Ruta AppImage inválida.")}
    verify_dir(path.parent().ok_or("Ruta AppImage inválida.")?,false)?;
    let mut file=OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC).open(path).map_err(|_|"AppImage local no disponible.")?;
    let st=file.metadata().map_err(|_|"AppImage local inválida.")?;
    if !st.is_file()||st.uid()!=uid()||st.nlink()!=1||st.mode()&0o022!=0||st.mode()&0o111==0||!(12..=MAX_EXPANDED).contains(&st.len()){return fail("AppImage local inválida.")}
    crate::store::same_file(path,&file)?;
    let mut magic=[0u8;12];file.read_exact(&mut magic).map_err(|_|"AppImage local inválida.")?;
    if !appimage_magic(&magic){return fail("El archivo no es una AppImage tipo 2.")}
    file.seek(SeekFrom::Start(0)).map_err(|_|"AppImage local ilegible.")?;Ok(file)
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct ImageBase{size:usize,sha:String,blocks:HashMap<(String,usize),u64>}
fn scan_image(file:&mut File)->Result<ImageBase>{
    let size=file.metadata().map_err(|_|"AppImage local inválida.")?.len() as usize;
    if !(12..=MAX_EXPANDED as usize).contains(&size){return fail("AppImage local inválida.")}
    file.seek(SeekFrom::Start(0)).map_err(|_|"AppImage local ilegible.")?;
    let mut sha=Sha256::new();let mut blocks=HashMap::new();let mut pos=0usize;
    let mut chunk=vec![0u8;BLOCK];
    while pos<size{
        let n=(size-pos).min(BLOCK);file.read_exact(&mut chunk[..n]).map_err(|_|"AppImage local modificada.")?;
        sha.update(&chunk[..n]);blocks.entry((hash(&chunk[..n]),n)).or_insert(pos as u64);pos+=n;
    }
    let mut extra=[0u8;1];if file.read(&mut extra).map_err(|_|"AppImage local ilegible.")?!=0{return fail("AppImage local modificada.")}
    Ok(ImageBase{size,sha:format!("{:x}",sha.finalize()),blocks})
}
#[derive(Clone)]
pub(super) struct ImagePlan{
    raw:Vec<u8>,signature:Vec<u8>,manifest:ImageManifest,base:ImageBase,
    pub download:usize,reused:usize,missing_blocks:usize,
}
impl ImagePlan{
    pub fn result(&self,target:&str)->Value{
        json!({"status":"available","mode":"appimage_delta","available":target,"latest":target,
            "message":"AppImage diferencial verificada. Se reutilizarán los bloques locales iguales y solo se descargarán los bloques faltantes.",
            "download_bytes":self.download,"reuse_bytes":self.manifest.size-self.download,
            "local_reuse_bytes":self.reused,"changed_files":[],"changed_blocks":self.missing_blocks,"total_blocks":self.manifest.blocks.len(),"full_required":self.reused==0})
    }
}
pub(super) fn plan_image(raw:Vec<u8>,sig:Vec<u8>,key:&Path,target:&str,machine:&str,path:&Path,assets:Option<&[Value]>)->Result<ImagePlan>{
    verify_signature(&raw,&sig,key)?;let m=image_manifest(&raw,target,machine)?;
    let mut file=open_image(path)?;let base=scan_image(&mut file)?;crate::store::same_file(path,&file)?;
    let mut missing=BTreeSet::new();let mut download=0usize;let mut reused=0usize;
    for b in &m.blocks{
        if let Some(assets)=assets{
            if listed(assets,&block_url(target,machine,&b.sha256)?)!=Some(b.size as u64){return fail("Publicación AppImage diferencial incompleta.")}
        }
        if base.blocks.contains_key(&(b.sha256.clone(),b.size)){reused+=b.size}
        else if missing.insert(&b.sha256){download+=b.size}
    }
    let missing_blocks=missing.len();
    Ok(ImagePlan{raw,signature:sig,manifest:m,base,download,reused,missing_blocks})
}
pub(super) fn stage_image(plan:&ImagePlan,key:&Path,path:&Path,root:&Path,target:&str,machine:&str,allow_full:bool,mut download:impl FnMut(&str,usize)->Result<Vec<u8>>)->Result<(PathBuf,String)>{
    if plan.reused==0&&!allow_full{return fail("No hay bloques reutilizables. Confirma la descarga completa explícitamente.")}
    verify_signature(&plan.raw,&plan.signature,key)?;
    if image_manifest(&plan.raw,target,machine)?!=plan.manifest{return fail("Manifiesto AppImage cambiado.")}
    let mut old=open_image(path)?;
    if scan_image(&mut old)?!=plan.base{return fail("La AppImage cambió desde la consulta. Busca actualizaciones de nuevo.")}
    crate::store::same_file(path,&old)?;
    ensure_root(root)?;
    let work=tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).prefix(".staging-appimage-").tempdir_in(root).map_err(|_|"No se pudo preparar la AppImage.")?;
    let name=format!("WireGauge-v{target}-linux-{machine}.AppImage");
    let mut out=OpenOptions::new().create_new(true).read(true).write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_CLOEXEC)
        .open(work.path().join(&name)).map_err(|_|"No se pudo preparar la AppImage.")?;
    let mut written=0usize;let mut sha=Sha256::new();let mut stored=HashMap::new();
    for b in &plan.manifest.blocks{
        let k=(b.sha256.clone(),b.size);
        let mut bytes=vec![0u8;b.size];
        if let Some(&offset)=plan.base.blocks.get(&k){
            old.seek(SeekFrom::Start(offset)).and_then(|_|old.read_exact(&mut bytes)).map_err(|_|"AppImage local modificada.")?;
        }else if let Some(&offset)=stored.get(&k){
            out.seek(SeekFrom::Start(offset)).and_then(|_|out.read_exact(&mut bytes)).map_err(|_|"Bloque preparado ilegible.")?;
        }else{bytes=download(&block_url(target,machine,&b.sha256)?,b.size)?;}
        exact(&bytes,b.size,&b.sha256)?;
        if written==0&&!appimage_magic(&bytes){return fail("La versión firmada no es una AppImage tipo 2.")}
        out.seek(SeekFrom::Start(written as u64)).and_then(|_|out.write_all(&bytes)).map_err(|_|"No se pudo guardar bloque.")?;
        sha.update(&bytes);stored.entry(k).or_insert(written as u64);written+=b.size;
    }
    let computed=format!("{:x}",sha.finalize());
    if written!=plan.manifest.size||computed!=plan.manifest.sha256{return fail("SHA-256 final AppImage incorrecto.")}
    out.set_permissions(fs::Permissions::from_mode(0o700)).and_then(|_|out.sync_all()).map_err(|_|"No se pudo sincronizar AppImage.")?;
    write_file(&work.path().join("appimage.blocks.json"),&plan.raw)?;
    write_file(&work.path().join("appimage.blocks.sig"),&plan.signature)?;
    sync_dir(work.path())?;
    let ready=root.join(format!("v{target}-appimage"));no_replace(work.path(),&ready)?;sync_dir(root)?;
    Ok((ready.join(name),computed))
}

#[cfg(test)]
mod image_tests{
    use super::*;
    use ed25519_dalek::{Signer,SigningKey,pkcs8::EncodePublicKey};
    fn image(value:u8)->Vec<u8>{
        let mut bytes=vec![b'A';BLOCK*3];bytes[..4].copy_from_slice(b"\x7fELF");bytes[8..11].copy_from_slice(b"AI\x02");
        bytes[BLOCK..BLOCK*2].fill(value);bytes[BLOCK*2..].fill(b'C');bytes
    }
    fn manifest(bytes:&[u8])->Vec<u8>{
        serde_json::to_vec(&json!({"schema":2,"kind":"appimage","version":"99.0.0","platform":"linux-x86_64",
            "size":bytes.len(),"sha256":hash(bytes),"block_size":BLOCK,"blocks":bytes.chunks(BLOCK).map(|b|json!({"size":b.len(),"sha256":hash(b)})).collect::<Vec<_>>() })).unwrap()
    }
    fn signed(raw:&[u8],dir:&Path)->(PathBuf,Vec<u8>){
        let mut bytes=[0u8;32];getrandom::fill(&mut bytes).unwrap();let s=SigningKey::from_bytes(&bytes);bytes.fill(0);
        let key=dir.join("pub.pem");write_file(&key,s.verifying_key().to_public_key_pem(Default::default()).unwrap().as_bytes()).unwrap();
        (key,s.sign(raw).to_bytes().to_vec())
    }
    #[test]fn inserts_only_missing_blocks_and_preserves_original(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("old.AppImage");let before=image(b'B');let after=image(b'X');
        write_file(&path,&before).unwrap();fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
        let raw=manifest(&after);let(key,sig)=signed(&raw,temp.path());
        let p=plan_image(raw,sig,&key,"99.0.0","x86_64",&path,None).unwrap();
        assert_eq!(p.download,BLOCK);assert_eq!(p.reused,2*BLOCK);let mut requests=0;
        let (ready,sha)=stage_image(&p,&key,&path,&temp.path().join("updates"),"99.0.0","x86_64",false,|url,size|{
            requests+=1;assert_eq!(size,BLOCK);assert!(url.ends_with(&hash(&after[BLOCK..BLOCK*2])));Ok(after[BLOCK..BLOCK*2].to_vec())
        }).unwrap();
        assert_eq!(requests,1);assert_eq!(sha,hash(&after));assert_eq!(fs::read(ready).unwrap(),after);assert_eq!(fs::read(path).unwrap(),before);
    }
    #[test]fn moved_and_repeated_blocks_reused_without_extra_download(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("old.AppImage");let before=image(b'B');
        let mut after=before[..BLOCK].to_vec();after.extend_from_slice(&before[BLOCK*2..]);after.extend_from_slice(&before[BLOCK..BLOCK*2]);after.extend_from_slice(&before[BLOCK*2..]);
        write_file(&path,&before).unwrap();fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
        let raw=manifest(&after);let(key,sig)=signed(&raw,temp.path());
        let p=plan_image(raw,sig,&key,"99.0.0","x86_64",&path,None).unwrap();
        assert_eq!(p.download,0);assert_eq!(p.reused,after.len());assert_eq!(p.missing_blocks,0);
        let (dest,_)=stage_image(&p,&key,&path,&temp.path().join("updates"),"99.0.0","x86_64",false,|_,_|panic!("must not download")).unwrap();
        assert_eq!(fs::read(dest).unwrap(),after);
    }
    #[test]fn rejects_tampered_base_blocks_and_full_implicit(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("old.AppImage");let before=image(b'B');let after=image(b'X');
        write_file(&path,&before).unwrap();fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
        let raw=manifest(&after);let(key,sig)=signed(&raw,temp.path());
        let p=plan_image(raw,sig,&key,"99.0.0","x86_64",&path,None).unwrap();
        fs::write(&path,image(b'Z')).unwrap();
        assert!(stage_image(&p,&key,&path,&temp.path().join("updates"),"99.0.0","x86_64",false,|_,_|panic!("must not download")).is_err());
        fs::write(&path,&before).unwrap();
        assert!(stage_image(&p,&key,&path,&temp.path().join("updates"),"99.0.0","x86_64",false,|_,_|Ok(vec![0u8;BLOCK])).is_err());
        let mut full=p.clone();full.reused=0;
        assert!(stage_image(&full,&key,&path,&temp.path().join("updates"),"99.0.0","x86_64",false,|_,_|panic!("must not download")).is_err());
        assert_eq!(fs::read(path).unwrap(),before);
    }
}
