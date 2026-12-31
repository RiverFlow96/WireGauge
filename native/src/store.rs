//! SQLite persistence compatible with WireGauge 0.4's Python schema.
//! A caller owns the Store behind the monitor mutex. No database or network workers hidden here.
use time::{Date, Duration as Days, Month};
use rusqlite::{Connection, OpenFlags, params, functions::FunctionFlags};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path, time::{Duration, SystemTime, UNIX_EPOCH}};

pub type Result<T> = std::result::Result<T,String>;
fn err(_e:rusqlite::Error)->String{"No se pudo leer o escribir la base de datos.".into()}
fn io_err(_e:std::io::Error)->String{"No se pudo abrir el almacenamiento local.".into()}
pub fn wall_time()->f64{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()}
pub fn day(wall:f64)->Result<String>{
    if !wall.is_finite()||wall.floor()<(i64::MIN as f64)||wall.floor()>=(i64::MAX as f64){return Err("Fecha inválida".into())}
    let secs=wall.floor() as i64;
    #[cfg(target_os="linux")] let local_date={
        // POSIX localtime_r uses the OS timezone database at this specific timestamp.
        // WireGauge never modifies TZ or other process environment variables at runtime.
        let input=libc::time_t::try_from(secs).map_err(|_|"Fecha inválida")?;
        let mut out=std::mem::MaybeUninit::<libc::tm>::uninit();
        let p=unsafe{libc::localtime_r(&input,out.as_mut_ptr())};
        if p.is_null(){return Err("No se pudo determinar la fecha local".into())}
        let tm=unsafe{out.assume_init()};
        let year=tm.tm_year.checked_add(1900).ok_or("Fecha inválida")?;
        let month=u8::try_from(tm.tm_mon+1).ok().and_then(|n|Month::try_from(n).ok()).ok_or("Fecha inválida")?;
        Date::from_calendar_date(year,month,u8::try_from(tm.tm_mday).map_err(|_|"Fecha inválida")?).map_err(|_|"Fecha inválida")?
    };
    #[cfg(not(target_os="linux"))] let local_date={
        let utc=time::OffsetDateTime::from_unix_timestamp(secs).map_err(|_|"Fecha inválida")?;
        let offset=time::UtcOffset::local_offset_at(utc).map_err(|_|"No se pudo determinar la zona horaria local")?;
        utc.to_offset(offset).date()
    };
    if !(1..=9999).contains(&local_date.year()){return Err("Fecha inválida".into())}
    Ok(local_date.to_string())
}
fn date(s:&str)->Result<Date>{Date::parse(s,time::macros::format_description!("[year]-[month]-[day]")).map_err(|_|"Fecha inválida".into())}
fn integer(n:u64)->Result<i64>{i64::try_from(n).map_err(|_|"Contador excede límite SQLite".into())}

/// Strip command-line arguments and paths from all new and historical process labels.
pub fn application_label(value:&str)->String{
    if value=="Sin atribuir"||value.starts_with("unknown"){return "Sin atribuir".into()}
    let cleaned=value.replace('\0'," ");
    let Some(word)=cleaned.split_whitespace().next() else{return "Sin atribuir".into()};
    let base=word.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
    if base.is_empty(){"Sin atribuir".into()}else{base.chars().take(128).collect()}
}
fn defaults()->Value{json!({"interface":"auto","budget_gb":0,"warning":80,"theme":"dark","units":"bytes","startup_animation":true,"motion":"system","accent":"radar","density":"comfortable","live_range":120})}
fn valid_setting(key:&str,value:&Value)->bool{
    match key{
        "interface"=>value.as_str().is_some_and(|s|!s.is_empty()&&s.len()<=1024&&!s.contains('\0')),
        "budget_gb"=>value.as_f64().is_some_and(|v|v.is_finite()&&(0.0..=1_000_000.0).contains(&v)),
        "warning"=>value.as_f64().is_some_and(|v|v.is_finite()&&(1.0..=100.0).contains(&v)),
        "theme"=>matches!(value.as_str(),Some("dark"|"light")),
        "units"=>matches!(value.as_str(),Some("bits"|"bytes")),
        "startup_animation"=>value.is_boolean(),
        "motion"=>matches!(value.as_str(),Some("system"|"reduce")),
        "accent"=>matches!(value.as_str(),Some("radar"|"ocean"|"iris"|"ember")),
        "density"=>matches!(value.as_str(),Some("comfortable"|"compact")),
        "live_range"=>matches!(value.as_u64(),Some(30|60|120)),
        _=>false,
    }
}
/// Trusted user data directories: no symlinks, non-root third-party owners, or
/// writable ancestors, except root-owned sticky directories (e.g. /tmp).
#[cfg(unix)]
fn directory_chain(path:&Path,user_leaf:bool,private:bool)->Result<()>{
    use std::os::unix::fs::MetadataExt;
    use std::path::Component;
    if !path.is_absolute()||path.components().any(|c|matches!(c,Component::ParentDir)){return Err("Ruta de almacenamiento no válida".into())}
    let uid=unsafe{libc::geteuid()};
    for (i,p) in path.ancestors().enumerate(){
        let m=p.symlink_metadata().map_err(io_err)?;
        let trusted_sticky=i>0&&m.uid()==0&&m.mode()&0o1000!=0;
        if !m.is_dir()||!(m.uid()==0||m.uid()==uid)||i==0&&user_leaf&&m.uid()!=uid||
            m.mode()&0o022!=0&&!trusted_sticky||i==0&&private&&m.mode()&0o077!=0{
            return Err("Directorio de almacenamiento no seguro".into())
        }
    }Ok(())
}
#[cfg(unix)]
pub fn secure_directory(path:&Path,private:bool)->Result<()>{directory_chain(path,true,private)}
#[cfg(unix)]
pub fn same_file(path:&Path,file:&fs::File)->Result<()>{
    use std::os::unix::fs::MetadataExt;
    let opened=file.metadata().map_err(io_err)?;let named=path.symlink_metadata().map_err(io_err)?;
    if opened.dev()!=named.dev()||opened.ino()!=named.ino()||named.is_symlink(){return Err("Archivo de almacenamiento cambiado".into())}
    Ok(())
}
#[cfg(unix)]
fn owned_regular(m:&fs::Metadata)->bool{
    use std::os::unix::fs::MetadataExt;
    m.is_file()&&m.uid()==unsafe{libc::geteuid()}&&m.nlink()==1&&m.mode()&0o022==0
}
pub struct Store{db:Connection}
impl Store{
    pub fn open(path:&Path)->Result<Self>{
        let path=if path.is_absolute(){path.to_path_buf()}else{std::env::current_dir().map_err(io_err)?.join(path)};
        if let Some(p)=path.parent().filter(|p|!p.as_os_str().is_empty()){
            if !p.exists(){
                #[cfg(unix)] {
                    use std::os::unix::fs::DirBuilderExt;
                    if let Some(ancestor)=p.ancestors().find(|d|d.symlink_metadata().is_ok()){directory_chain(ancestor,false,false)?}
                    let mut builder=fs::DirBuilder::new();builder.recursive(true).mode(0o700);builder.create(p).map_err(io_err)?;
                }
                #[cfg(not(unix))] fs::create_dir_all(p).map_err(io_err)?;
            }
            #[cfg(unix)] secure_directory(p,false)?;
        }
        if path.symlink_metadata().map(|m|m.is_symlink()||!m.is_file()).unwrap_or(false){return Err("Ruta de almacenamiento no válida".into())}
        // Check SQLite sidecars before its VFS opens them; a private user directory and
        // NOFOLLOW flags block unrelated users redirecting SQLite writes.
        #[cfg(unix)] {
            for suffix in ["-wal","-shm","-journal"]{
                let mut p=path.as_os_str().to_os_string();p.push(suffix);
                match fs::symlink_metadata(&p){Ok(m) if owned_regular(&m)=>{},Ok(_)=>return Err("Archivo auxiliar SQLite no seguro".into()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(io_err(e))}
            }
        }
        #[cfg(unix)] let fd={
            use std::os::unix::fs::{OpenOptionsExt,PermissionsExt};
            let f=fs::OpenOptions::new().create(true).write(true).truncate(false).mode(0o600)
                .custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK|libc::O_CLOEXEC).open(&path).map_err(io_err)?;
            if !owned_regular(&f.metadata().map_err(io_err)?){return Err("Archivo de almacenamiento no seguro".into())}
            f.set_permissions(fs::Permissions::from_mode(0o600)).map_err(io_err)?;
            same_file(&path,&f)?;f
        };
        // Do not interpret file: URIs or follow symlinks in the SQLite VFS.
        let flags=(OpenFlags::default()&!OpenFlags::SQLITE_OPEN_URI)|OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let db=Connection::open_with_flags(&path,flags).map_err(err)?;
        #[cfg(unix)] same_file(&path,&fd)?;
        Self::init(db)
    }
    pub fn in_memory()->Result<Self>{Self::init(Connection::open_in_memory().map_err(err)?)}
    fn init(db:Connection)->Result<Self>{
        db.busy_timeout(Duration::from_millis(3000)).map_err(err)?;
        db.execute_batch("PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS traffic (day TEXT, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface));
CREATE TABLE IF NOT EXISTS minute (ts INTEGER, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(ts,iface));
CREATE TABLE IF NOT EXISTS apps (day TEXT, iface TEXT, app TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface,app));
CREATE TABLE IF NOT EXISTS config (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- Read queries are always scoped to an adapter, while the original primary keys
-- lead with time to support retention. Keep both access paths.
CREATE INDEX IF NOT EXISTS wg_traffic_iface_day ON traffic(iface,day);
CREATE INDEX IF NOT EXISTS wg_minute_iface_ts ON minute(iface,ts);
CREATE INDEX IF NOT EXISTS wg_apps_iface_day ON apps(iface,day);").map_err(err)?;
        db.create_scalar_function("application_label",1,FunctionFlags::SQLITE_DETERMINISTIC,|ctx|Ok(application_label(&ctx.get::<String>(0)?))).map_err(err)?;
        Ok(Self{db})
    }
    pub fn add_traffic(&mut self,records:&[(String,u64,u64)],wall:f64)->Result<()>{
        let date=day(wall)?;let minute=(wall.floor() as i64).div_euclid(60)*60;
        let tx=self.db.transaction().map_err(err)?;
        for (iface,rx,tx_bytes) in records{
            let rx=integer(*rx)?;let tx_bytes=integer(*tx_bytes)?;
            if tx.execute("INSERT INTO traffic VALUES(?,?,?,?) ON CONFLICT(day,iface) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx WHERE typeof(rx)='integer' AND typeof(tx)='integer' AND rx>=0 AND tx>=0 AND rx<=9223372036854775807-excluded.rx AND tx<=9223372036854775807-excluded.tx",params![date,iface,rx,tx_bytes]).map_err(err)?!=1{return Err("Contador excede límite SQLite".into())}
            if tx.execute("INSERT INTO minute VALUES(?,?,?,?) ON CONFLICT(ts,iface) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx WHERE typeof(rx)='integer' AND typeof(tx)='integer' AND rx>=0 AND tx>=0 AND rx<=9223372036854775807-excluded.rx AND tx<=9223372036854775807-excluded.tx",params![minute,iface,rx,tx_bytes]).map_err(err)?!=1{return Err("Contador excede límite SQLite".into())}
        } tx.commit().map_err(err)
    }
    pub fn add_apps(&mut self,iface:&str,rows:&[Value],wall:f64)->Result<()>{
        let date=day(wall)?;let tx=self.db.transaction().map_err(err)?;
        for row in rows{
            let name=application_label(row["app"].as_str().ok_or("Proceso inválido")?);
            let rx=integer(row["rx"].as_u64().ok_or("Contador inválido")?)?;
            let up=integer(row["tx"].as_u64().ok_or("Contador inválido")?)?;
            if tx.execute("INSERT INTO apps VALUES(?,?,?,?,?) ON CONFLICT(day,iface,app) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx WHERE typeof(rx)='integer' AND typeof(tx)='integer' AND rx>=0 AND tx>=0 AND rx<=9223372036854775807-excluded.rx AND tx<=9223372036854775807-excluded.tx",params![date,iface,name,rx,up]).map_err(err)?!=1{return Err("Contador excede límite SQLite".into())}
        }tx.commit().map_err(err)
    }
    pub fn prune(&mut self,wall:f64)->Result<()>{
        let oldest=day(wall-366.0*86400.0)?;
        let tx=self.db.transaction().map_err(err)?;
        tx.execute("DELETE FROM minute WHERE ts<?",params![(wall-30.0*86400.0) as i64]).map_err(err)?;
        tx.execute("DELETE FROM traffic WHERE day<?",params![oldest]).map_err(err)?;
        tx.execute("DELETE FROM apps WHERE day<?",params![oldest]).map_err(err)?;
        tx.commit().map_err(err)
    }
    pub fn history(&self,iface:&str,days:u32,wall:f64)->Result<Value>{
        let days=days.clamp(1,366);let today=day(wall)?;
        let first=date(&today)?.checked_sub(Days::days(i64::from(days-1))).ok_or("Fecha inválida")?;
        let mut stmt=self.db.prepare("SELECT day,rx,tx FROM traffic WHERE iface=? AND day>=? AND day<=? ORDER BY day").map_err(err)?;
        let rows=stmt.query_map(params![iface,first.to_string(),today],|r|Ok((r.get::<_,String>(0)?,(r.get::<_,i64>(1)?,r.get::<_,i64>(2)?)))).map_err(err)?;
        let data: BTreeMap<_,_>=rows.collect::<std::result::Result<_,_>>().map_err(err)?;
        Ok(json!((0..days).map(|i|{
            let d=(first+Days::days(i64::from(i))).to_string();
            let sample=data.get(&d);let(rx,tx)=sample.copied().unwrap_or((0,0));
            json!({"day":d,"rx":rx,"tx":tx,"observed":sample.is_some()})
        }).collect::<Vec<_>>()))
    }
    pub fn minutes(&self,iface:&str,hours:u32,wall:f64)->Result<Value>{
        day(wall)?;let end=(wall.floor() as i64).div_euclid(60)*60;let start=end-i64::from(hours.clamp(1,24))*3600+60;
        let mut stmt=self.db.prepare("SELECT ts,rx,tx FROM minute WHERE iface=? AND ts>=? AND ts<=?").map_err(err)?;
        let rows=stmt.query_map(params![iface,start,end],|r|Ok((r.get::<_,i64>(0)?,(r.get::<_,i64>(1)?,r.get::<_,i64>(2)?)))).map_err(err)?;
        let data:BTreeMap<_,_>=rows.collect::<std::result::Result<_,_>>().map_err(err)?;
        Ok(json!((start..=end).step_by(60).map(|ts|{let sample=data.get(&ts);let(rx,tx)=sample.copied().unwrap_or((0,0));json!({"ts":ts,"rx":rx,"tx":tx,"observed":sample.is_some()})}).collect::<Vec<_>>()))
    }
    /// Exact single-row lookup for Waybar. Absence is not zero observed bytes.
    #[cfg(target_os="linux")]
    pub fn today_traffic(&self,iface:&str,wall:f64)->Result<Option<(u64,u64)>>{
        use rusqlite::OptionalExtension;
        let d=day(wall)?;
        let row=self.db.query_row("SELECT rx,tx FROM traffic WHERE iface=? AND day=?",params![iface,d],
            |r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional().map_err(err)?;
        Ok(row.and_then(|(rx,tx)|Some((u64::try_from(rx).ok()?,u64::try_from(tx).ok()?))))
    }
    pub fn totals(&self,iface:&str,wall:f64)->Result<Value>{
        let d=day(wall)?;let month=format!("{}%",&d[..7]);
        let today=self.db.query_row("SELECT COALESCE(SUM(rx),0),COALESCE(SUM(tx),0) FROM traffic WHERE iface=? AND day=?",params![iface,d],|r|Ok(json!({"rx":r.get::<_,i64>(0)?,"tx":r.get::<_,i64>(1)?}))).map_err(err)?;
        let month=self.db.query_row("SELECT COALESCE(SUM(rx),0),COALESCE(SUM(tx),0) FROM traffic WHERE iface=? AND day LIKE ?",params![iface,month],|r|Ok(json!({"rx":r.get::<_,i64>(0)?,"tx":r.get::<_,i64>(1)?}))).map_err(err)?;
        let total=self.db.query_row("SELECT COALESCE(SUM(rx),0),COALESCE(SUM(tx),0) FROM traffic WHERE iface=?",params![iface],|r|Ok(json!({"rx":r.get::<_,i64>(0)?,"tx":r.get::<_,i64>(1)?}))).map_err(err)?;
        Ok(json!({"today":today,"month":month,"total":total}))
    }
    pub fn apps(&self,iface:&str,period:&str,wall:f64)->Result<Value>{
        let d=day(wall)?;
        let(condition,param)=match period{"today"=>("day=?",d),"month"=>("day LIKE ?",format!("{}%",&d[..7])),"all"=>("day<=?",d),_=>return Err("Periodo inválido".into())};
        let mut stmt=self.db.prepare(&format!("SELECT application_label(app) AS label,SUM(rx),SUM(tx) FROM apps WHERE iface=? AND {condition} GROUP BY label ORDER BY SUM(rx)+SUM(tx) DESC LIMIT 500")).map_err(err)?;
        let rows=stmt.query_map(params![iface,param],|r|Ok(json!({"app":r.get::<_,String>(0)?,"rx":r.get::<_,i64>(1)?,"tx":r.get::<_,i64>(2)?}))).map_err(err)?;
        Ok(json!(rows.collect::<std::result::Result<Vec<_>,_>>().map_err(err)?))
    }
    pub fn directory(&self)->Option<std::path::PathBuf>{self.db.path().filter(|p|!p.is_empty()).and_then(|p|Path::new(p).parent()).map(Path::to_path_buf)}
    pub fn config(&self)->Result<Value>{
        let mut out=defaults();
        let mut stmt=self.db.prepare("SELECT key,value FROM config").map_err(err)?;
        let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(err)?;
        for r in rows{let(k,s)=r.map_err(err)?;if let Ok(v)=serde_json::from_str::<Value>(&s){if valid_setting(&k,&v)&&k!="units"{out[&k]=v}}}
        Ok(out)
    }
    pub fn save_config(&mut self,cfg:&Value)->Result<()>{
        let obj=cfg.as_object().ok_or("Configuración inválida")?;
        if obj.iter().any(|(k,v)|!valid_setting(k,v)){return Err("Configuración inválida".into())}
        let tx=self.db.transaction().map_err(err)?;
        for(k,v)in obj{tx.execute("INSERT INTO config VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![k,if k=="units"{json!("bytes")}else{v.clone()}.to_string()]).map_err(err)?;}
        tx.commit().map_err(err)
    }
    pub fn apps_csv(&self,iface:&str,period:&str,wall:f64)->Result<String>{
        let rows=self.apps(iface,period,wall)?;
        let mut w=csv::WriterBuilder::new().terminator(csv::Terminator::CRLF).from_writer(Vec::new());
        w.write_record(["application","interface","rx_bytes","tx_bytes","period"]).map_err(csv_err)?;
        for r in rows.as_array().ok_or("Aplicaciones inválidas")?{
            w.write_record([csv_cell(r["app"].as_str().unwrap_or("Sin atribuir")),csv_cell(iface),r["rx"].to_string(),r["tx"].to_string(),period.to_string()]).map_err(csv_err)?;
        }finish_csv(w)
    }
    pub fn traffic_csv(&self,iface:&str,days:u32,wall:f64)->Result<String>{
        let rows=self.history(iface,days,wall)?;
        let mut w=csv::WriterBuilder::new().terminator(csv::Terminator::CRLF).from_writer(Vec::new());
        w.write_record(["date","interface","rx_bytes","tx_bytes","observed"]).map_err(csv_err)?;
        for r in rows.as_array().ok_or("Historial inválido")?{
            w.write_record([r["day"].as_str().unwrap_or_default().into(),csv_cell(iface),r["rx"].to_string(),r["tx"].to_string(),if r["observed"]==true{"True".into()}else{"False".into()}]).map_err(csv_err)?;
        }finish_csv(w)
    }
    pub fn csv(&self,iface:&str,days:u32,wall:f64)->Result<String>{self.traffic_csv(iface,days,wall)}
}
fn csv_err(_e:csv::Error)->String{"No se pudo exportar el CSV".into()}
fn finish_csv(w:csv::Writer<Vec<u8>>)->Result<String>{String::from_utf8(w.into_inner().map_err(|_|"No se pudo exportar el CSV")?).map_err(|_|"No se pudo exportar el CSV".into())}
fn csv_cell(s:&str)->String{
    let probe=s.trim_start_matches(|c:char|c.is_whitespace()||c=='\u{feff}');
    if s.starts_with(['\t','\r','\n'])||probe.starts_with(['=','+','-','@']){format!("'{s}")}else{s.to_string()}
}

#[cfg(test)] mod tests{
    use super::*;
    fn wall()->f64{
        let utc=time::macros::datetime!(2026-12-31 00:00 UTC).unix_timestamp();
        // Pick the middle of the target LOCAL calendar date regardless of timezone.
        let first=(-24i64..=48).map(|h|(utc+h*3600) as f64).find(|w|day(*w).ok().as_deref()==Some("2026-12-31")).expect("OS local date must be supported");
        first+12.0*3600.0
    }
    #[test] fn legacy_schema_and_isolation(){
        let mut s=Store::in_memory().unwrap();let w=wall();
        s.add_traffic(&[("eth0".into(),100,50),("tun0".into(),100,50)],w).unwrap();
        s.add_traffic(&[("eth0".into(),200,10)],w+1.0).unwrap();
        assert_eq!(s.totals("eth0",w).unwrap()["today"],json!({"rx":300,"tx":60}));
        assert_eq!(s.totals("tun0",w).unwrap()["today"],json!({"rx":100,"tx":50}));
        assert_eq!(s.totals("eth0",w+86400.0).unwrap()["month"]["rx"],0);
        let h=s.history("eth0",3,w).unwrap();assert_eq!(h[0]["observed"],false);assert_eq!(h[2]["observed"],true);
        let m=s.minutes("eth0",1,w).unwrap();assert_eq!(m.as_array().unwrap().len(),60);assert_eq!(m[59]["rx"],300);
        assert!(s.traffic_csv("eth0",1,w).unwrap().contains("2026-12-31,eth0,300,60,True"));
    }
    #[test] fn adapter_indexes_match_hot_read_queries(){
        let s=Store::in_memory().unwrap();
        for (sql,name) in [
            ("EXPLAIN QUERY PLAN SELECT day,rx,tx FROM traffic WHERE iface='eth0' AND day>='2026-01-01' AND day<='2026-12-31' ORDER BY day","wg_traffic_iface_day"),
            ("EXPLAIN QUERY PLAN SELECT ts,rx,tx FROM minute WHERE iface='eth0' AND ts>=100 AND ts<=200","wg_minute_iface_ts"),
            ("EXPLAIN QUERY PLAN SELECT application_label(app),SUM(rx),SUM(tx) FROM apps WHERE iface='eth0' AND day<='2026-12-31' GROUP BY application_label(app)","wg_apps_iface_day"),
        ]{
            let mut stmt=s.db.prepare(sql).unwrap();
            let details=stmt.query_map([],|r|r.get::<_,String>(3)).unwrap().collect::<std::result::Result<Vec<_>,_>>().unwrap().join("\n");
            assert!(details.contains(name),"{sql}: {details}");
            assert!(details.contains("SEARCH"),"{details}");
        }
    }
    #[test] fn old_process_labels_private(){
        let mut s=Store::in_memory().unwrap();let w=wall();
        s.db.execute("INSERT INTO apps VALUES(?,?,?,?,?)",params![day(w).unwrap(),"eth0","/usr/bin/chromium --token=private",10,20]).unwrap();
        s.add_apps("eth0",&[json!({"app":"chromium --flag=new","rx":5,"tx":8}),json!({"app":"=1+1","rx":0,"tx":1})],w).unwrap();
        assert_eq!(s.apps("eth0","today",w).unwrap()[0],json!({"app":"chromium","rx":15,"tx":28}));
        let csv=s.apps_csv("eth0","today",w).unwrap();assert!(!csv.contains("private"));assert!(csv.contains("'=1+1"));
    }
    #[test] fn refuses_overflow_atomically(){
        let mut s=Store::in_memory().unwrap();let w=wall();
        s.add_traffic(&[("eth0".into(),i64::MAX as u64,0)],w).unwrap();
        assert!(s.add_traffic(&[("eth0".into(),1,1)],w).is_err());
        assert_eq!(s.totals("eth0",w).unwrap()["today"]["rx"],json!(i64::MAX));
    }
    #[test] fn opens_legacy_file_without_renaming_tables(){
        let dir=std::env::temp_dir().join(format!("wiregauge-store-test-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let path=dir.join("traffic.sqlite3");
        fs::create_dir_all(&dir).unwrap();
        let old=Connection::open(&path).unwrap();
        old.execute_batch("CREATE TABLE traffic (day TEXT, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface));CREATE TABLE minute (ts INTEGER, iface TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(ts,iface));CREATE TABLE apps (day TEXT, iface TEXT, app TEXT, rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY(day,iface,app));CREATE TABLE config (key TEXT PRIMARY KEY, value TEXT NOT NULL);").unwrap();
        old.execute("INSERT INTO traffic VALUES(?,?,?,?)",params![day(wall()).unwrap(),"eth0",12,34]).unwrap();
        old.execute("INSERT INTO config VALUES(?,?)",params!["foreign_legacy_key","123"]).unwrap();
        old.execute("INSERT INTO config VALUES(?,?)",params!["theme","\"light\""]).unwrap();
        drop(old);
        let reopened=Store::open(&path).unwrap();assert_eq!(reopened.config().unwrap()["theme"],"light");
        assert_eq!(reopened.config().unwrap()["live_range"],120);
        assert_eq!(reopened.totals("eth0",wall()).unwrap()["total"],json!({"rx":12,"tx":34}));
        assert_eq!(reopened.db.query_row("SELECT value FROM config WHERE key='foreign_legacy_key'",[],|r|r.get::<_,String>(0)).unwrap(),"123");
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(fs::metadata(&path).unwrap().permissions().mode()&0o777,0o600)}
        drop(reopened);fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(unix)] #[test] fn refuses_unsafe_database_and_sidecar_paths(){
        use std::os::unix::fs::symlink;
        let temp=std::env::temp_dir().join(format!("wiregauge-unsafe-test-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&temp).unwrap();
        let victim=temp.join("victim");fs::write(&victim,b"do not modify").unwrap();
        let db=temp.join("data.sqlite");symlink(&victim,&db).unwrap();
        assert!(Store::open(&db).is_err());assert_eq!(fs::read(&victim).unwrap(),b"do not modify");
        fs::remove_file(&db).unwrap();fs::hard_link(&victim,&db).unwrap();
        assert!(Store::open(&db).is_err());fs::remove_file(&db).unwrap();
        symlink(&victim,temp.join("data.sqlite-wal")).unwrap();
        assert!(Store::open(&db).is_err());assert_eq!(fs::read(&victim).unwrap(),b"do not modify");
        fs::remove_dir_all(temp).unwrap();
    }
    #[test] fn csv_formula_whitespace(){assert_eq!(csv_cell("  =2"),"'  =2");}
    #[test] fn old_bit_preference_normalizes_to_bytes(){
        let mut s=Store::in_memory().unwrap();
        assert_eq!(s.config().unwrap()["units"],"bytes");
        s.db.execute("INSERT INTO config VALUES('units','\"bits\"')",[]).unwrap();
        assert_eq!(s.config().unwrap()["units"],"bytes");
        s.save_config(&json!({"units":"bits"})).unwrap();
        assert_eq!(s.config().unwrap()["units"],"bytes");
        assert_eq!(s.db.query_row("SELECT value FROM config WHERE key='units'",[],|r|r.get::<_,String>(0)).unwrap(),"\"bytes\"");
    }
    #[test] fn settings_and_retention(){
        let mut s=Store::in_memory().unwrap();let w=wall();
        s.save_config(&json!({"theme":"light","startup_animation":false,"accent":"iris"})).unwrap();assert_eq!(s.config().unwrap()["theme"],"light");
        assert!(s.save_config(&json!({"live_range":90})).is_err());
        s.add_traffic(&[("eth0".into(),10,20)],w-400.0*86400.0).unwrap();s.add_traffic(&[("eth0".into(),30,40)],w).unwrap();
        s.prune(w).unwrap();assert_eq!(s.totals("eth0",w).unwrap()["total"]["rx"],30);
    }
}
