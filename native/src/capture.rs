//! Linux-only privileged capture boundary. A fixed root-owned helper is invoked with
//! one validated interface; no shell, arbitrary commands, raw arguments or credentials are stored.
use crate::{monitor::Monitor,store::{application_label,Result}};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,HashMap},sync::{Arc,Mutex},time::{Duration,Instant}};
const MAX_LINE:usize=8192;
const MAX_ROWS:usize=2000;
const MAX_IDENTITIES:usize=100_000;
const MAX_COUNTER:u64=1_000_000_000_000_000;
const HELPER:&str="/usr/local/libexec/wiregauge-capture";
const PKEXEC:&str="/usr/bin/pkexec";

#[derive(Clone,Debug)]
struct Trace{key:[u8;32],app:String,pid:u64,rx:u64,tx:u64}
fn valid_iface(name:&str)->bool{
    !name.is_empty()&&name.len()<=64&&!name.starts_with('-')&&name.bytes().all(|c|c.is_ascii_alphanumeric()||b"_.:@-".contains(&c))
}
fn trace(line:&str)->Option<Trace>{
    if line.len()>MAX_LINE{return None}
    let mut fields=line.trim().split('\t');let identifier=fields.next()?;
    let parse=|s:&str|s.parse::<f64>().ok().filter(|v|v.is_finite()&&*v>=0.0&&*v<=MAX_COUNTER as f64).map(|v|v as u64);
    let tx=parse(fields.next()?)?;let rx=parse(fields.next()?)?;if fields.next().is_some(){return None}
    let mut identity=identifier.rsplitn(3,'/');let uid=identity.next().and_then(|s|s.parse::<u64>().ok());
    let pid=identity.next().and_then(|s|s.parse::<u64>().ok());let supplied=identity.next();
    let (pid,name)=if let(Some(_),Some(pid),Some(name))=(uid,pid,supplied){(pid,name)}else{(0,identifier)};
    let app=if name.starts_with("unknown")||pid==0{"Sin atribuir".into()}else{application_label(name)};
    Some(Trace{key:Sha256::digest(identifier.as_bytes()).into(),app,pid,rx,tx})
}
#[derive(Default)] struct Accounting{previous:HashMap<[u8;32],(u64,u64,Instant)>,time:Option<Instant>}
impl Accounting{
    fn update(&mut self,rows:Vec<Trace>,now:Instant)->Result<Vec<Value>>{
        // One identity can be repeated by a malformed trace; a single sample counts once.
        let elapsed=self.time.map(|t|now.saturating_duration_since(t).as_secs_f64().max(0.05)).unwrap_or(2.0);
        self.previous.retain(|_,r|now.saturating_duration_since(r.2)<Duration::from_secs(3600));
        let mut unique=BTreeMap::new();for row in rows{unique.insert(row.key,row);}
        let mut grouped:BTreeMap<String,(u64,u64,Vec<u64>)>=BTreeMap::new();
        for row in unique.into_values(){
            let old=self.previous.get(&row.key);
            let rx=old.map(|v|if row.rx>=v.0{row.rx-v.0}else{row.rx}).unwrap_or(row.rx);
            let tx=old.map(|v|if row.tx>=v.1{row.tx-v.1}else{row.tx}).unwrap_or(row.tx);
            if old.is_none()&&self.previous.len()>=MAX_IDENTITIES{return Err("Demasiados procesos de captura".into())}
            self.previous.insert(row.key,(row.rx,row.tx,now));
            let g=grouped.entry(row.app).or_default();g.0=g.0.checked_add(rx).filter(|v|*v<=MAX_COUNTER).ok_or("Contador inválido")?;g.1=g.1.checked_add(tx).filter(|v|*v<=MAX_COUNTER).ok_or("Contador inválido")?;
            if row.pid!=0&&!g.2.contains(&row.pid)&&g.2.len()<50{g.2.push(row.pid)}
        }
        self.time=Some(now);
        Ok(grouped.into_iter().map(|(app,(rx,tx,pids))|json!({"app":app,"rx":rx,"tx":tx,"pids":pids,"rx_rate":rx as f64/elapsed,"tx_rate":tx as f64/elapsed})).collect())
    }
}
#[cfg(target_os="linux")] pub fn helper_available()->bool{
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    fn trusted(path:&Path,file:bool)->bool{
        let Ok(m)=path.symlink_metadata()else{return false};
        if m.uid()!=0||m.mode()&0o022!=0{return false}
        if file{m.is_file()&&m.mode()&0o111!=0}else{m.is_dir()}
    }
    // Verify the helper itself and the directories from which it can be replaced.
    let p=Path::new(HELPER);
    trusted(p,true)&&p.ancestors().skip(1).all(|d|trusted(d,false))&&trusted(Path::new(PKEXEC),true)
}
#[cfg(not(target_os="linux"))] pub fn helper_available()->bool{false}

#[cfg(target_os="linux")]
fn capture_command(iface:&str)->Result<std::process::Command>{
    use std::process::{Command,Stdio};
    if !valid_iface(iface){return Err("Interfaz no disponible".into())}
    let mut command=Command::new(PKEXEC);
    command.args(["--disable-internal-agent",HELPER,iface]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    Ok(command)
}
#[derive(Default)] struct Control{
    phase:&'static str,interface:Option<String>,message:String,
    #[cfg(target_os="linux")] stdin:Option<std::process::ChildStdin>,
    stopping_at:Option<Instant>,
}
impl Control{
    fn value(&self)->Value{json!({"available":helper_available(),"phase":if self.phase.is_empty(){"idle"}else{self.phase},"interface":self.interface,"message":self.message})}
}
#[derive(Clone)]
pub struct CaptureManager{monitor:Arc<Mutex<Monitor>>,control:Arc<Mutex<Control>>}
impl CaptureManager{
    pub fn new(monitor:Arc<Mutex<Monitor>>)->Self{
        let s=Self{monitor,control:Arc::new(Mutex::new(Control{phase:"idle",..Default::default()}))};
        if let Ok(mut m)=s.monitor.lock(){m.capture_control=s.state()}
        s
    }
    pub fn state(&self)->Value{self.control.lock().map(|c|c.value()).unwrap_or_else(|_|json!({"available":false,"phase":"error","interface":null,"message":"Captura no disponible."}))}
    #[cfg(not(target_os="linux"))]pub fn start(&self)->Result<Value>{Err("Captura por proceso no disponible en Windows.".into())}
    #[cfg(target_os="linux")]pub fn start(&self)->Result<Value>{
        use std::{fs::OpenOptions,os::unix::fs::{MetadataExt,OpenOptionsExt}};
        use fs2::FileExt;
        // Lock order is monitor -> control everywhere both locks are needed.
        let mut m=self.monitor.lock().map_err(|_|"Captura no disponible")?;
        let iface=m.app_interface()?.filter(|i|valid_iface(i)&&m.current.contains_key(i)).ok_or("Selecciona un túnel de forma explícita; no hay interfaz disponible.")?;
        if !helper_available(){return Err("Instala el componente de captura con ./install.sh --capture-support y un agente Polkit.".into())}
        let mut c=self.control.lock().map_err(|_|"Captura no disponible")?;
        if c.interface.is_some(){return Err("Ya existe una captura de escritorio.".into())}
        let dir=m.store.directory().ok_or("Almacenamiento de captura no disponible")?;
        crate::store::secure_directory(&dir,false)?;
        let lock_path=dir.join(format!("capture-{iface}.lock"));
        let lock=OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW|libc::O_CLOEXEC|libc::O_NONBLOCK).open(&lock_path).map_err(|_|"No se pudo abrir el bloqueo de captura")?;
        let meta=lock.metadata().map_err(|_|"Bloqueo de captura inválido")?;
        // The lock must be a normal non-writable-by-others file owned by the current effective user.
        if !meta.is_file()||meta.uid()!=unsafe{libc::geteuid()}||meta.nlink()!=1||meta.mode()&0o022!=0{return Err("Bloqueo de captura inválido".into())}
        lock.try_lock_exclusive().map_err(|_|"Cierra la captura existente.")?;crate::store::same_file(&lock_path,&lock)?;
        let mut child=capture_command(&iface)?.spawn().map_err(|_|"No se pudo iniciar la captura; comprueba Polkit.")?;
        let (Some(stdin),Some(stdout))=(child.stdin.take(),child.stdout.take())else{
            let _=child.kill();let _=child.wait();return Err("No se pudo abrir el canal de captura".into())
        };
        c.interface=Some(iface.clone());c.phase="starting";c.message="Autoriza la captura en el diálogo del sistema.".into();c.stdin=Some(stdin);c.stopping_at=None;
        m.clear_capture(&iface);m.capture_control=c.value();let answer=m.capture_control.clone();
        let manager=self.clone();drop(c);drop(m);
        // The worker owns this exact child, lock and pipe. No PID is accepted from request data.
        std::thread::spawn(move||{manager.worker(child,stdout,lock,iface);});
        Ok(answer)
    }
    fn stop_reason(&self,reason:&str)->Result<Value>{
        let mut m=self.monitor.lock().map_err(|_|"Captura no disponible")?;
        let mut c=self.control.lock().map_err(|_|"Captura no disponible")?;
        if let Some(iface)=c.interface.clone(){
            if c.phase!="stopping"{
                c.phase="stopping";c.message=reason.into();c.stopping_at=Some(Instant::now());
                #[cfg(target_os="linux")] {c.stdin.take();}
                m.clear_capture(&iface);
            }
        }
        m.capture_control=c.value();Ok(m.capture_control.clone())
    }
    pub fn stop(&self)->Result<Value>{self.stop_reason("Captura detenida.")}
    pub fn reconcile(&self){
        if let (Ok(mut m),Ok(mut c))=(self.monitor.lock(),self.control.lock()){
            let target=m.app_interface().ok().flatten();
            if let Some(iface)=c.interface.clone(){
                if Some(&iface)!=target.as_ref()&&c.phase!="stopping"{
                    c.phase="stopping";c.message="La ruta cambió. Inicia la captura de nuevo en la interfaz correcta.".into();c.stopping_at=Some(Instant::now());
                    #[cfg(target_os="linux")] {c.stdin.take();}
                    m.clear_capture(&iface);m.capture_control=c.value();
                }
            }
        }
    }
    #[cfg(target_os="linux")] fn ingest_batch(&self,iface:&str,rows:Vec<Value>)->Result<()>{
        let mut m=self.monitor.lock().map_err(|_|"Captura no disponible")?;
        let mut c=self.control.lock().map_err(|_|"Captura no disponible")?;
        if c.phase=="stopping"||c.interface.as_deref()!=Some(iface){return Ok(())}
        if m.app_interface()?.as_deref()!=Some(iface){
            c.phase="stopping";c.message="La ruta cambió. Inicia la captura de nuevo en la interfaz correcta.".into();c.stopping_at=Some(Instant::now());c.stdin.take();m.clear_capture(iface);
        }else{
            m.ingest(&json!({"interface":iface,"rows":rows}))?;
            c.phase="active";c.message.clear();
        }
        m.capture_control=c.value();Ok(())
    }
    #[cfg(target_os="linux")] fn begin_batch(&self,iface:&str){
        if let (Ok(mut m),Ok(mut c))=(self.monitor.lock(),self.control.lock()){
            if c.phase!="stopping"&&c.interface.as_deref()==Some(iface){c.phase="active";c.message.clear();m.capture_control=c.value();}
        }
    }
    #[cfg(target_os="linux")] fn worker(&self,mut child:std::process::Child,mut stdout:std::process::ChildStdout,_lock:std::fs::File,iface:String){
        use std::{io::Read,os::fd::AsRawFd};
        let mut buf=[0u8;4096];let mut line=Vec::new();let mut rows=Vec::new();let mut seen=false;let mut accounting=Accounting::default();let mut failed=false;let mut killed=false;
        // A bounded poll loop avoids blocking on an unterminated line or stalled helper.
        loop{
            let stopping=self.control.lock().ok().and_then(|c|c.stopping_at);
            if stopping.is_some_and(|at|at.elapsed()>Duration::from_secs(4))&&!killed{
                // If the spawned process is still waiting for authorization, cancel it.
                // An elevated child is not killed unless the OS permits it; stdin EOF remains the contract.
                let _=child.kill();killed=true;
            }
            let mut pollfd=libc::pollfd{fd:stdout.as_raw_fd(),events:libc::POLLIN,revents:0};
            // This points to one stack-allocated valid pollfd and is bounded to 200ms.
            let n=unsafe{libc::poll(&mut pollfd,1,200)};
            if n<0{if std::io::Error::last_os_error().kind()==std::io::ErrorKind::Interrupted{continue}failed=true;break}
            if n==0{match child.try_wait(){Ok(Some(_))=>break,Ok(None)=>continue,Err(_)=>{failed=true;break}}}
            let n=match stdout.read(&mut buf){Ok(0)=>break,Ok(n)=>n,Err(_)=>{failed=true;break}};
            if stopping.is_some(){continue}
            for b in &buf[..n]{
                if *b!=b'\n'{
                    if line.len()>=MAX_LINE{failed=true;break}line.push(*b);continue
                }
                let text=match std::str::from_utf8(&line){Ok(t)=>t,Err(_)=>{line.clear();continue}};
                if text.trim().starts_with("Refreshing"){
                    if seen{
                        match accounting.update(std::mem::take(&mut rows),Instant::now()).and_then(|r|self.ingest_batch(&iface,r)){Ok(())=>{},Err(_)=>{failed=true;break}}
                    }else{seen=true;accounting.time=Some(Instant::now());self.begin_batch(&iface);}
                }else if seen{
                    if let Some(r)=trace(text){if rows.len()>=MAX_ROWS{failed=true;break}rows.push(r)}
                }
                line.clear();
            }
            if failed{break}
        }
        // Close only the spawned helper's private stdin; never manage arbitrary processes.
        let requested=self.control.lock().map(|mut c|{c.stdin.take();c.phase=="stopping"}).unwrap_or(false);
        if !requested{
            if let (Ok(mut m),Ok(mut c))=(self.monitor.lock(),self.control.lock()){
                c.phase="stopping";c.message="Finalizando captura.".into();m.clear_capture(&iface);m.capture_control=c.value();
            }
        }
        // Wait boundedly for the root helper's EOF cleanup. If the process has not exited,
        // attempt to cancel it but retain lock/state while it remains alive.
        let deadline=Instant::now()+Duration::from_secs(4);
        loop{
            match child.try_wait(){Ok(Some(_))|Err(_)=>break,Ok(None)=>{}}
            if Instant::now()>=deadline{let _=child.kill();break}
            std::thread::sleep(Duration::from_millis(50));
        }
        // Keep lock until actual exit, including a helper awaiting authorization.
        let _=child.wait();
        if let (Ok(mut m),Ok(mut c))=(self.monitor.lock(),self.control.lock()){
            c.phase=if requested{"idle"}else{"error"};
            if !requested{c.message=if failed{"Captura finalizada: salida inválida o no se pudo guardar.".into()}else{"Captura finalizada o autorización denegada. Comprueba NetHogs y el agente Polkit.".into()}}
            c.interface=None;c.stopping_at=None;m.clear_capture(&iface);m.capture_control=c.value();
        }
    }
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]fn strict_trace_parsing_private_labels(){
        let t=trace("/usr/bin/firefox --token=private/55/1000\t12\t30").unwrap();
        assert_eq!(t.app,"firefox");assert_eq!((t.rx,t.tx,t.pid),(30,12,55));
        assert!(trace("a/1/1\tNaN\t30").is_none());assert!(trace("a/1/1\t-1\t30").is_none());assert!(trace("a/1/1\t1\t30\textra").is_none());
        assert_eq!(trace("unknown/0/0\t1\t2").unwrap().app,"Sin atribuir");
        assert!(!valid_iface("../eth0"));assert!(!valid_iface("-h"));assert!(!valid_iface("tun0;sh"));assert!(valid_iface("tun0"));
    }
    #[cfg(target_os="linux")] #[test]fn command_is_fixed(){
        let cmd=capture_command("tun0").unwrap();
        assert_eq!(cmd.get_program(),std::ffi::OsStr::new(PKEXEC));
        assert_eq!(cmd.get_args().map(|x|x.to_str().unwrap()).collect::<Vec<_>>(),["--disable-internal-agent",HELPER,"tun0"]);
        assert!(capture_command("-h").is_err());
    }
    #[test]fn counters_delta_group_and_reset(){
        let mut a=Accounting::default();let now=Instant::now();let mk=|s|trace(s).unwrap();
        let a0=a.update(vec![mk("/bin/firefox/1/1000\t20\t100"),mk("/bin/firefox/2/1000\t5\t20")],now).unwrap();
        assert_eq!(a0[0]["rx"],120);assert_eq!(a0[0]["tx"],25);
        let a1=a.update(vec![mk("/bin/firefox/1/1000\t25\t130"),mk("/bin/firefox/2/1000\t1\t5")],now+Duration::from_secs(2)).unwrap();
        assert_eq!(a1[0]["rx"],35);assert_eq!(a1[0]["tx"],6);
    }
}
