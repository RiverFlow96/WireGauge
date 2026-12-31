//! In-process Rust state and accounting compatible with the legacy dashboard JSON.
//! Access via a single caller-owned Mutex. This module never performs external requests.
use crate::{Interface,NetworkInfo,Snapshot,counters,network_info,recommend};
#[cfg(test)]use crate::Counts;
use crate::store::{Store,Result,wall_time,application_label};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,VecDeque},time::{Instant,Duration}};
const SERIES_LIMIT:usize=120;
const CAPTURE_EXPIRY:Duration=Duration::from_secs(8);
struct Capture{rows:Vec<Value>,at:Instant,wall:f64}

pub struct Monitor{
    pub store:Store,
    pub current:Snapshot,
    pub net:NetworkInfo,
    pub geo:Value,
    pub capture_control:Value,
    pub error:Option<String>,
    previous:Snapshot,
    previous_time:Option<Instant>,
    last_info:Option<Instant>,
    metadata_stale:bool,
    series:BTreeMap<String,VecDeque<Value>>,
    capture:BTreeMap<String,Capture>,
    last_prune:Option<f64>,
    started:f64,
    pub last_sample:Option<f64>,
}
impl Monitor{
    pub fn new(store:Store)->Self{Self{store,current:Snapshot::new(),net:NetworkInfo::default(),geo:json!({}),capture_control:json!({"available":false,"phase":"idle"}),error:None,previous:Snapshot::new(),previous_time:None,last_info:None,metadata_stale:true,series:BTreeMap::new(),capture:BTreeMap::new(),last_prune:None,started:wall_time(),last_sample:None}}
    pub fn sample(&mut self)->Result<()>{
        let now=Instant::now();let wall=wall_time();
        let sample=(||{
            let snapshot=counters().map_err(|_|"No se pudieron leer los contadores de red.".to_string())?;
            let refresh=self.last_info.is_none_or(|last|now.saturating_duration_since(last)>Duration::from_secs(10))||
                snapshot.keys().ne(self.current.keys());
            let info=if refresh{Some(network_info(snapshot.clone()).map_err(|_|()))}else{None};
            self.sample_with_metadata(snapshot,info,wall,now)
        })();
        if let Err(e)=&sample{self.error=Some(e.chars().take(300).collect())}
        sample
    }
    /// Explicit fixture entry point. Rates are computed from two real or test snapshots,
    /// never inferred from packets, UI activity or accumulated totals.
    pub fn sample_with(&mut self,current:Snapshot,info:Option<NetworkInfo>,wall:f64,now:Instant)->Result<()>{
        self.sample_with_metadata(current,info.map(Ok),wall,now)
    }
    fn sample_with_metadata(&mut self,current:Snapshot,info:Option<std::result::Result<NetworkInfo,()>>,wall:f64,now:Instant)->Result<()>{
        if !wall.is_finite(){return Err("Fecha inválida".into())}
        if current.is_empty(){return Err("No hay contadores de red disponibles.".into())}
        // A rejected instant must not replace the previous baseline: doing so
        // silently loses bytes on the next valid sample.
        if self.previous_time.is_some_and(|old|now<=old){return Err("Instante de medición no válido.".into())}
        let elapsed=self.previous_time.map(|old|now.duration_since(old).as_secs_f64());
        let mut records=Vec::new();
        if elapsed.is_some(){
            for (name,count) in &current{
                if let Some(old)=self.previous.get(name){
                    records.push((name.clone(),count.rx.saturating_sub(old.rx),count.tx.saturating_sub(old.tx)));
                }
            }
        }
        self.store.add_traffic(&records,wall)?;
        // The persisted transaction succeeded; advance baseline before any other DB operations.
        if let Some(e)=elapsed{
            for (name,rx,tx) in &records{
                let q=self.series.entry(name.clone()).or_default();
                let rx_observed=self.previous.get(name).zip(current.get(name)).is_some_and(|(old,new)|new.rx>=old.rx);
                let tx_observed=self.previous.get(name).zip(current.get(name)).is_some_and(|(old,new)|new.tx>=old.tx);
                q.push_back(json!({"ts":wall,"rx":*rx as f64/e,"tx":*tx as f64/e,"rx_observed":rx_observed,"tx_observed":tx_observed}));
                while q.len()>SERIES_LIMIT{q.pop_front();}
            }
        }
        self.series.retain(|name,_|current.contains_key(name));
        self.capture.retain(|name,_|current.contains_key(name));
        self.previous=current.clone();self.previous_time=Some(now);self.current=current;
        match info{
            Some(Ok(info))=>{self.net=info;self.last_info=Some(now);self.metadata_stale=false;}
            Some(Err(()))=>{
                // Counter collection and metadata collection are separate OS
                // operations. Keep real byte history even if the latter fails,
                // but do not present stale routes, addresses or tunnel status.
                self.net=counter_only_info(&self.net,&self.current);
                self.last_info=None; // retry on the next tick
                self.metadata_stale=true;
            }
            None=>{}
        }
        self.net.interfaces.retain(|r|self.current.contains_key(&r.name));
        self.net.tunnels.retain(|n|self.current.contains_key(n));
        if self.net.recommended.as_ref().is_some_and(|n|!self.current.contains_key(n)){self.net.recommended=if self.metadata_stale{None}else{recommend(&self.net.interfaces,self.net.route_device.as_deref())};}
        if self.net.route_device.as_ref().is_some_and(|n|!self.current.contains_key(n)){self.net.route_device=None;}
        for row in &mut self.net.interfaces{if let Some(count)=self.current.get(&row.name){row.counts=*count}}
        self.last_sample=Some(wall);self.error=None;
        if self.last_prune.is_none_or(|last|wall-last>86400.0){self.store.prune(wall)?;self.last_prune=Some(wall);}
        Ok(())
    }
    pub fn selected(&self)->Result<Option<String>>{
        let cfg=self.store.config()?;
        Ok(match cfg["interface"].as_str(){Some("auto")|None=>self.net.recommended.clone(),Some(n)=>Some(n.to_string())})
    }
    pub fn app_interface(&self)->Result<Option<String>>{
        if cfg!(target_os="windows")||self.metadata_stale||self.error.is_some(){return Ok(None)}
        let selected=self.selected()?;
        let active=self.net.tunnels.iter().filter(|x|{let n=x.to_lowercase();!["killintrf","leakintrf","killswitch"].iter().any(|p|n.contains(p))}).collect::<Vec<_>>();
        if selected.as_ref().is_some_and(|s|active.contains(&s)){return Ok(selected)}
        if self.net.route_device.as_ref().is_some_and(|s|active.contains(&s)){return Ok(self.net.route_device.clone())}
        match active.len(){0=>Ok(selected),1=>Ok(Some(active[0].clone())),_=>Ok(None)}
    }
    pub fn configure(&mut self,payload:&Value)->Result<Value>{
        let changes=payload.as_object().ok_or("Configuración inválida")?;
        let mut merged=self.store.config()?;
        let obj=merged.as_object_mut().ok_or("Configuración inválida")?;
        if changes.keys().any(|k|!obj.contains_key(k)){return Err("Configuración inválida".into())}
        obj.extend(changes.clone());
        let iface=merged["interface"].as_str().ok_or("Interfaz no disponible")?;
        if iface!="auto"&&!self.current.contains_key(iface){return Err("Interfaz no disponible".into())}
        self.store.save_config(&merged)?;
        Ok(merged)
    }
    pub fn ingest(&mut self,data:&Value)->Result<()> {self.ingest_with(data,wall_time(),Instant::now())}
    pub fn ingest_with(&mut self,data:&Value,wall:f64,now:Instant)->Result<()>{
        if cfg!(target_os="windows"){return Err("Atribución por proceso no disponible en Windows.".into())}
        let iface=data["interface"].as_str().ok_or("Interfaz no disponible")?;
        if !self.current.contains_key(iface){return Err("Interfaz no disponible".into())}
        let rows=data["rows"].as_array().filter(|x|x.len()<=2000).ok_or("Lista inválida")?;
        let mut clean=Vec::with_capacity(rows.len());
        for row in rows{
            let app=application_label(row["app"].as_str().ok_or("Proceso inválido")?);
            let mut vals=[0.0;4];
            for (i,k) in ["rx","tx","rx_rate","tx_rate"].iter().enumerate(){
                vals[i]=row[*k].as_f64().filter(|v|v.is_finite()&&(0.0..=1e15).contains(v)).ok_or("Contador inválido")?;
            }
            let pids=row["pids"].as_array().map(|r|r.iter().take(50).filter_map(|p|p.as_u64().filter(|p|*p>0)).collect::<Vec<_>>()).unwrap_or_default();
            clean.push(json!({"app":app,"rx":vals[0] as u64,"tx":vals[1] as u64,"rx_rate":vals[2],"tx_rate":vals[3],"pids":pids}));
        }
        self.store.add_apps(iface,&clean,wall)?;
        self.capture.insert(iface.into(),Capture{rows:clean,at:now,wall});
        Ok(())
    }
    pub fn clear_capture(&mut self,iface:&str){self.capture.remove(iface);}
    #[cfg(target_os="linux")]
    pub fn waybar_data(&self)->Result<crate::waybar::Reply>{self.waybar_data_with(wall_time(),Instant::now())}
    #[cfg(target_os="linux")]
    fn waybar_data_with(&self,wall:f64,now:Instant)->Result<crate::waybar::Reply>{
        use crate::waybar::{Observation,RateUnits,Reply,tunnel_status};
        let cfg=self.store.config()?;
        let selected=match cfg["interface"].as_str(){Some("auto")|None=>self.net.recommended.clone(),Some(n)=>Some(n.to_string())};
        let row=selected.as_ref().and_then(|n|self.net.interfaces.iter().find(|r|&r.name==n&&self.current.contains_key(n)));
        let fresh=self.error.is_none()&&self.previous_time.is_some_and(|t|now.saturating_duration_since(t)<=Duration::from_secs(8))&&self.last_sample.is_some_and(|t|wall-t<=8.0);
        let last=row.filter(|_|fresh).and_then(|r|self.series.get(&r.name)).and_then(|q|q.back());
        let rate=|key:&str,flag:&str|last.filter(|v|v[flag].as_bool()==Some(true)).and_then(|v|v[key].as_f64());
        Ok(Reply{schema:1,observation:Observation{
            interface:row.map(|r|r.display_name.clone()),
            state:row.filter(|_|fresh&&!self.metadata_stale).map(|r|r.state.clone()),
            tunnel:tunnel_status(&self.net,fresh&&!self.metadata_stale),
            rx:rate("rx","rx_observed"),tx:rate("tx","tx_observed"),
            today:selected.as_deref().and_then(|n|self.store.today_traffic(n,wall).ok().flatten()),
            units:RateUnits::Bytes,
        }})
    }
    pub fn state(&self)->Result<Value>{self.state_with(wall_time(),Instant::now())}
    pub fn state_with(&self,wall:f64,now:Instant)->Result<Value>{
        let cfg=self.store.config()?;let selected=self.selected()?;let app_iface=self.app_interface()?;
        let iface=selected.as_deref().unwrap_or_default();let app=app_iface.as_deref().unwrap_or_default();
        let stale=self.previous_time.is_some_and(|last|now.saturating_duration_since(last)>Duration::from_secs(8))||self.last_sample.is_some_and(|last|wall-last>8.0);
        let rates=self.series.get(iface).cloned().unwrap_or_default();
        let live=if stale||self.error.is_some(){json!({"rx":0,"tx":0,"ts":null})}else{rates.back().cloned().unwrap_or_else(||json!({"rx":0,"tx":0,"ts":null}))};
        let totals=self.store.totals(iface,wall)?;
        let apps=if cfg!(target_os="windows"){json!([])}else{self.store.apps(app,"today",wall)?};
        let capture=self.capture.get(app);let active=capture.is_some_and(|c|now.saturating_duration_since(c.at)<CAPTURE_EXPIRY);
        let budget=cfg["budget_gb"].as_f64().unwrap_or_default()*1e9;
        let budget_percent=if budget>0.0{Some((totals["month"]["rx"].as_f64().unwrap_or_default()+totals["month"]["tx"].as_f64().unwrap_or_default())/budget*100.0).filter(|v|v.is_finite())}else{None};
        let error=self.error.clone().or_else(||if stale{Some("Colector sin muestras recientes".to_string())}else{None});
        let mut out=serde_json::to_value(&self.net).map_err(|_|"Estado de red inválido")?;
        let obj=out.as_object_mut().ok_or("Estado de red inválido")?;
        let dynamic=json!({"version":env!("CARGO_PKG_VERSION"),"collector":"rust","started":self.started,"now":wall,"error":error,
            "config":cfg,"selected":selected,"live":live,"series":rates,"totals":totals,"capabilities":crate::capabilities(),
            "metadata_stale":self.metadata_stale,
            "history":self.store.history(iface,30,wall)?,"minutes":self.store.minutes(iface,1,wall)?,
            "apps":apps,"app_interface":app_iface,"capture_control":self.capture_control,
            "capture":{"active":active,"interface":app_iface,"last":capture.map(|c|c.wall),"live":if active{capture.map(|c|c.rows.clone()).unwrap_or_default()}else{vec![]}},
            "geo":self.geo,"budget_percent":budget_percent});
        obj.extend(dynamic.as_object().cloned().ok_or("Estado inválido")?);
        Ok(out)
    }
}

// Preserve a previously observed adapter label and the known physical selection
// only while its key still exists. Never assume a new unknown adapter is a
// physical uplink or VPN. An explicit selection remains available for counters.
fn counter_only_info(previous:&NetworkInfo,current:&Snapshot)->NetworkInfo{
    let interfaces=current.iter().map(|(name,counts)|{
        let old=previous.interfaces.iter().find(|row|row.name==*name);
        Interface{
            name:name.clone(),
            display_name:old.map(|row|row.display_name.clone()).unwrap_or_else(||name.clone()),
            kind:old.filter(|row|row.kind=="loopback").map(|_|"loopback").unwrap_or("unknown").into(),
            state:"unknown".into(),mac:String::new(),mtu:None,link_mbps:None,
            addresses:vec![],gateway:None,default:false,counts:*counts,
        }
    }).collect();
    NetworkInfo{
        interfaces,recommended:previous.recommended.as_ref().filter(|n|current.contains_key(*n)).cloned(),
        warnings:vec!["Metadatos de red no disponibles; los contadores siguen registrándose.".into()],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn sample(rx:u64,tx:u64)->Snapshot{BTreeMap::from([("eth0".into(),Counts{rx,tx,..Default::default()})])}
    fn monitor()->Monitor{Monitor::new(Store::in_memory().unwrap())}
    #[test] fn no_fabricated_rates_and_config(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        let net=NetworkInfo{recommended:Some("eth0".into()),..Default::default()};
        m.sample_with(sample(100,200),Some(net),w,t).unwrap();
        assert!(m.state_with(w,t).unwrap()["live"]["ts"].is_null());
        m.sample_with(sample(120,240),None,w+2.0,t+Duration::from_secs(2)).unwrap();
        let s=m.state_with(w+2.0,t+Duration::from_secs(2)).unwrap();
        assert_eq!(s["live"]["rx"],10.0);assert_eq!(s["totals"]["today"]["rx"],20);
        m.configure(&json!({"budget_gb":50,"accent":"iris"})).unwrap();
        assert!(m.configure(&json!({"warning":true})).is_err());assert!(m.configure(&json!({"interface":"missing"})).is_err());
        m.sample_with(sample(1,250),None,w+3.0,t+Duration::from_secs(3)).unwrap();
        assert_eq!(m.state_with(w+3.0,t+Duration::from_secs(3)).unwrap()["live"]["rx"],0.0);
    }

    #[cfg(target_os="linux")]
    #[test]fn waybar_reuses_observed_rates_and_single_adapter_totals(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        let mut net=counter_only_info(&NetworkInfo::default(),&sample(100,200));
        net.recommended=Some("eth0".into());net.route_device=Some("eth0".into());
        net.interfaces[0].state="up".into();
        m.sample_with(sample(100,200),Some(net),w,t).unwrap();
        let first=m.waybar_data_with(w,t).unwrap().observation;assert_eq!(first.rx,None);assert_eq!(first.today,None);
        m.sample_with(sample(100,220),None,w+1.0,t+Duration::from_secs(1)).unwrap();
        let live=m.waybar_data_with(w+1.0,t+Duration::from_secs(1)).unwrap().observation;
        assert_eq!(live.rx,Some(0.0));assert_eq!(live.tx,Some(20.0));assert_eq!(live.today,Some((0,20)));
        m.sample_with(sample(1,230),None,w+2.0,t+Duration::from_secs(2)).unwrap();
        let reset=m.waybar_data_with(w+2.0,t+Duration::from_secs(2)).unwrap().observation;
        assert_eq!(reset.rx,None);assert_eq!(reset.tx,Some(10.0));assert_eq!(reset.today,Some((0,30)));
        let stale=m.waybar_data_with(w+11.0,t+Duration::from_secs(11)).unwrap().observation;
        assert_eq!(stale.rx,None);assert_eq!(stale.tx,None);assert_eq!(stale.today,Some((0,30)));
        assert_eq!(stale.tunnel,crate::waybar::TunnelState::Unknown);
        m.configure(&json!({"units":"bits"})).unwrap();
        m.sample_with(sample(1001,1_000_230),None,w+3.0,t+Duration::from_secs(3)).unwrap();
        let live=m.waybar_data_with(w+3.0,t+Duration::from_secs(3)).unwrap().observation;
        assert_eq!(live.rx,Some(1000.0));assert_eq!(live.tx,Some(1_000_000.0));
        assert_eq!(crate::waybar::output(live,true).text,"↓ 1 KB/s  ↑ 1 MB/s");
    }
    #[test]fn failed_metadata_keeps_real_counters_and_invalidates_route(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        let mut net=counter_only_info(&NetworkInfo::default(),&sample(100,200));
        net.recommended=Some("eth0".into());net.route_device=Some("eth0".into());
        net.tunnels=vec!["eth0".into()];net.dns=vec!["192.0.2.1".into()];
        net.interfaces[0].gateway=Some("192.0.2.1".into());
        m.sample_with(sample(100,200),Some(net.clone()),w,t).unwrap();
        m.sample_with_metadata(sample(150,220),Some(Err(())),w+1.0,t+Duration::from_secs(1)).unwrap();
        let s=m.state_with(w+1.0,t+Duration::from_secs(1)).unwrap();
        assert_eq!(s["metadata_stale"],true);
        assert_eq!(s["live"]["rx"],50.0);assert_eq!(s["totals"]["today"]["tx"],20);
        assert!(s["error"].is_null());assert!(s["route_device"].is_null());
        assert_eq!(s["tunnels"],json!([]));assert_eq!(s["dns"],json!([]));
        assert!(s["interfaces"][0]["gateway"].is_null());
        assert!(m.app_interface().unwrap().is_none());assert!(m.last_info.is_none());
        m.sample_with(sample(180,250),Some(net),w+2.0,t+Duration::from_secs(2)).unwrap();
        let recovered=m.state_with(w+2.0,t+Duration::from_secs(2)).unwrap();
        assert_eq!(recovered["metadata_stale"],false);assert_eq!(recovered["totals"]["today"]["rx"],80);
    }
    #[test]fn metadata_failure_on_first_sample_preserves_selectable_adapters(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        m.sample_with_metadata(sample(100,200),Some(Err(())),w,t).unwrap();
        let s=m.state_with(w,t).unwrap();
        assert!(s["selected"].is_null());assert_eq!(s["interfaces"][0]["name"],"eth0");
        m.configure(&json!({"interface":"eth0"})).unwrap();
        m.sample_with_metadata(sample(120,240),Some(Err(())),w+1.0,t+Duration::from_secs(1)).unwrap();
        assert_eq!(m.state_with(w+1.0,t+Duration::from_secs(1)).unwrap()["live"]["rx"],20.0);
    }
    #[test]fn rejected_instant_and_empty_snapshot_do_not_lose_bytes(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        let net=NetworkInfo{recommended:Some("eth0".into()),..Default::default()};
        m.sample_with(sample(100,200),Some(net),w,t).unwrap();
        assert!(m.sample_with(sample(109,210),None,w,t).is_err());
        assert!(m.sample_with(Snapshot::new(),None,w+1.0,t+Duration::from_secs(1)).is_err());
        m.sample_with(sample(120,240),None,w+2.0,t+Duration::from_secs(2)).unwrap();
        let s=m.state_with(w+2.0,t+Duration::from_secs(2)).unwrap();
        assert_eq!(s["live"]["rx"],10.0);assert_eq!(s["totals"]["today"]["rx"],20);
    }
    #[cfg(target_os="windows")] #[test] fn windows_capture_is_explicitly_unavailable(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        let net=NetworkInfo{recommended:Some("eth0".into()),..Default::default()};
        m.sample_with(sample(100,200),Some(net),w,t).unwrap();
        assert_eq!(m.app_interface().unwrap(),None);
        assert!(m.ingest_with(&json!({"interface":"eth0","rows":[]}),w,t).is_err());
        let s=m.state_with(w,t).unwrap();assert!(s["app_interface"].is_null());assert_eq!(s["capture"]["active"],false);
    }
    #[cfg(not(target_os="windows"))]
    #[test] fn capture_validation_and_expiry(){
        let mut m=monitor();let t=Instant::now();let w=wall_time();
        let net=NetworkInfo{recommended:Some("eth0".into()),..Default::default()};
        m.sample_with(sample(100,200),Some(net),w,t).unwrap();
        let row=json!({"interface":"eth0","rows":[{"app":"/usr/bin/firefox --private","rx":50,"tx":20,"rx_rate":25.0,"tx_rate":10.0,"pids":[12,-1,true]}]});
        m.ingest_with(&row,w,t).unwrap();
        let s=m.state_with(w,t).unwrap();assert_eq!(s["apps"][0]["app"],"firefox");assert_eq!(s["capture"]["active"],true);
        assert_eq!(s["capture"]["live"][0]["pids"],json!([12]));
        assert_eq!(m.state_with(w+9.0,t+Duration::from_secs(9)).unwrap()["capture"]["active"],false);
        assert!(m.ingest_with(&json!({"interface":"eth0","rows":[{"app":"a","rx":-1,"tx":0,"rx_rate":0,"tx_rate":0}]}),w,t).is_err());
    }
}
