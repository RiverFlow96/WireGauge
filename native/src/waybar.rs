//! Linux Waybar integration. A one-shot reader of the running native backend,
//! or two passive kernel snapshots when that backend is not available.
//! No subprocess, daemon, database write, packet capture, geolocation or VPN operation.
use crate::{Counts, NetworkInfo, Snapshot, counters, network_info};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    net::{SocketAddr,TcpStream},
    time::{Duration,Instant},
};

const MAX_RESPONSE:usize=16*1024;
const LOCAL_DEADLINE:Duration=Duration::from_millis(450);
const SAMPLE_DELAY:Duration=Duration::from_millis(250);

#[derive(Clone,Copy,Debug,Default,Deserialize,Serialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum TunnelState { Detected, NotDetected, #[default] Unknown }

#[derive(Clone,Copy,Debug,Default,Deserialize,Serialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum RateUnits { #[default] #[serde(alias="bits")] Bytes }

#[derive(Clone,Debug,Default,Deserialize,Serialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub interface:Option<String>,
    pub state:Option<String>,
    pub tunnel:TunnelState,
    pub rx:Option<f64>,
    pub tx:Option<f64>,
    pub today:Option<(u64,u64)>,
    pub units:RateUnits,
}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply { pub schema:u8,pub observation:Observation }
#[derive(Debug,Serialize)]
pub struct Output { pub text:String,pub tooltip:String,pub class:Vec<&'static str> }

pub fn tunnel_status(net:&NetworkInfo,metadata_valid:bool)->TunnelState{
    if !metadata_valid{TunnelState::Unknown}
    else if !net.tunnels.is_empty(){TunnelState::Detected}
    else if net.route_device.is_some(){TunnelState::NotDetected}
    else{TunnelState::Unknown}
}

fn updated_rate(before:u64,after:u64,elapsed:f64)->Option<f64>{
    if !elapsed.is_finite()||elapsed<=0.0{return None}
    let delta=after.checked_sub(before)?;
    valid_rate(delta as f64/elapsed)
}
fn valid_rate(n:f64)->Option<f64>{(n.is_finite()&&n>=0.0).then_some(n)}
fn rates(old:Option<&Counts>,new:Option<&Counts>,elapsed:f64)->(Option<f64>,Option<f64>){
    match (old,new){
        (Some(a),Some(b))=>(updated_rate(a.rx,b.rx,elapsed),updated_rate(a.tx,b.tx,elapsed)),
        _=>(None,None),
    }
}
fn observe_snapshots(before:&Snapshot,after:&Snapshot,elapsed:f64,net:&NetworkInfo)->Observation{
    let selected=net.recommended.as_ref().and_then(|name|net.interfaces.iter().find(|row|&row.name==name));
    let Some(row)=selected else{return Observation{tunnel:tunnel_status(net,true),..Default::default()}};
    let(rx,tx)=rates(before.get(&row.name),after.get(&row.name),elapsed);
    Observation{interface:Some(row.display_name.clone()),state:Some(row.state.clone()),rx,tx,
        tunnel:tunnel_status(net,true),today:None,units:RateUnits::Bytes}
}
pub fn passive_observation()->Observation{
    let Ok(before)=counters()else{return Observation::default()};
    let start=Instant::now();
    std::thread::sleep(SAMPLE_DELAY);
    let Ok(after)=counters()else{return Observation::default()};
    let elapsed=start.elapsed().as_secs_f64();
    let Ok(net)=network_info(after.clone())else{return Observation::default()};
    observe_snapshots(&before,&after,elapsed,&net)
}

// Only a direct private IPv4 loopback endpoint can be contacted. The token is
// supplied by the validated session file, never an argument, output or log.
pub fn from_service(addr:SocketAddr,token:&str)->Option<Observation>{
    if addr.ip()!=std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)||addr.port()==0||
        !(32..=128).contains(&token.len())||!token.bytes().all(|c|c.is_ascii_alphanumeric()||b"-_".contains(&c)){return None}
    let deadline=Instant::now()+LOCAL_DEADLINE;
    let remaining=||deadline.checked_duration_since(Instant::now()).filter(|d|!d.is_zero());
    let mut stream=TcpStream::connect_timeout(&addr,remaining()?).ok()?;
    stream.set_write_timeout(Some(remaining()?)).ok()?;
    write!(stream,"GET /{token}/api/waybar HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\n\r\n").ok()?;
    let mut bytes=Vec::with_capacity(1024);let mut chunk=[0u8;1024];
    // Total deadline, not just an idle timeout; a slow/trickling peer cannot
    // keep a Waybar poll alive indefinitely.
    loop{
        stream.set_read_timeout(Some(remaining()?)).ok()?;
        let n=stream.read(&mut chunk).ok()?;
        if n==0{break}
        if bytes.len()+n>MAX_RESPONSE{return None}
        bytes.extend_from_slice(&chunk[..n]);
    }
    parse_reply(&bytes)
}
fn parse_reply(bytes:&[u8])->Option<Observation>{
    if bytes.len()>MAX_RESPONSE{return None}
    let raw=std::str::from_utf8(bytes).ok()?;
    let (head,body)=raw.split_once("\r\n\r\n")?;
    let mut lines=head.lines();
    let mut status=lines.next()?.split_whitespace();
    if !matches!(status.next(),Some("HTTP/1.0"|"HTTP/1.1"))||status.next()!=Some("200"){return None}
    let mut length=None;
    for line in lines{
        let (name,value)=line.split_once(':')?;
        if name.eq_ignore_ascii_case("transfer-encoding"){return None}
        if name.eq_ignore_ascii_case("content-length"){
            if length.is_some(){return None}
            length=Some(value.trim().parse::<usize>().ok()?);
        }
    }
    if length!=Some(body.len()){return None}
    let reply:Reply=serde_json::from_str(body).ok()?;
    if reply.schema!=1{return None}
    let obs=reply.observation;
    if obs.rx.is_some_and(|n|valid_rate(n).is_none())||obs.tx.is_some_and(|n|valid_rate(n).is_none()){return None}
    Some(obs)
}

// Output is plain text even if a Waybar config omits escape:true. Dynamic
// adapter labels cannot inject Pango markup, control characters or newlines.
fn plain(s:&str)->String{
    s.chars().filter(|c|!c.is_control()).take(96).map(|c|match c{'<'=>'＜','>'=>'＞','&'=>'＆',_=>c}).collect()
}
fn scaled(n:f64,units:&[&str])->String{
    if !n.is_finite()||n<0.0{return "—".into()}
    let mut value=n;let mut i=0;
    while value>=1000.0&&i+1<units.len(){value/=1000.0;i+=1}
    if i==0{return format!("{value:.0} {}",units[i])}
    format!("{} {}",format!("{value:.1}").trim_end_matches('0').trim_end_matches('.'),units[i])
}
fn speed(n:Option<f64>)->String{
    let Some(n)=n else{return "—".into()};
    scaled(n,&["B/s","KB/s","MB/s","GB/s","TB/s"])
}
fn bytes(n:u64)->String{scaled(n as f64,&["B","KB","MB","GB","TB","PB","EB"])}
pub fn output(obs:Observation,service:bool)->Output{
    let rx=speed(obs.rx);let tx=speed(obs.tx);
    let interface=obs.interface.as_deref().map(plain).filter(|s|!s.is_empty()).unwrap_or_else(||"No disponible".into());
    let state=match obs.state.as_deref(){Some("up")=>"Activa",Some("down")=>"Inactiva",Some("dormant")=>"En espera",_=>"Desconocido"};
    let vpn=match obs.tunnel{TunnelState::Detected=>"Túnel detectado",TunnelState::NotDetected=>"Ningún túnel detectado",TunnelState::Unknown=>"Desconocido"};
    let today=obs.today.map(|(r,t)|format!("{} (↓ {} · ↑ {})",bytes(r.saturating_add(t)),bytes(r),bytes(t)))
        .unwrap_or_else(||if service{"No disponible o sin muestras de hoy".into()}else{"No disponible sin colector activo".into()});
    let quality=if obs.rx.is_some()&&obs.tx.is_some(){"online"}else if obs.interface.is_some(){"partial"}else{"offline"};
    let source=if service{"Colector WireGauge"}else{"Contadores locales del kernel"};
    let mut class=vec![quality,if service{"service"}else{"local"}];
    if obs.tunnel==TunnelState::Detected{class.push("vpn")}
    Output{
        text:format!("↓ {rx}  ↑ {tx}"),
        tooltip:format!("WireGauge · {source}\nInterfaz: {interface}\nEstado: {state}\nDescarga: {rx}\nSubida: {tx}\nVPN: {vpn}\nConsumo hoy: {today}"),
        class,
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::collections::BTreeMap;
    fn snapshot(rx:u64,tx:u64)->Snapshot{BTreeMap::from([("eth0".into(),Counts{rx,tx,..Default::default()})])}
    #[test]fn unknown_zero_and_counter_resets_are_distinct(){
        let a=snapshot(100,200);let b=snapshot(100,250);
        assert_eq!(rates(a.get("eth0"),b.get("eth0"),0.5),(Some(0.0),Some(100.0)));
        assert_eq!(rates(b.get("eth0"),a.get("eth0"),1.0),(Some(0.0),None));
        assert_eq!(rates(None,b.get("eth0"),1.0),(None,None));
        assert_eq!(rates(a.get("eth0"),b.get("eth0"),0.0),(None,None));
        let x=output(Observation{rx:Some(0.0),tx:None,interface:Some("<bad>\n&nick".into()),..Default::default()},false);
        assert_eq!(x.text,"↓ 0 B/s  ↑ —");
        assert!(x.tooltip.contains("＜bad＞＆nick"));assert!(!x.tooltip.contains("<bad>"));
        assert!(x.tooltip.contains("VPN: Desconocido"));assert!(x.tooltip.contains("No disponible sin colector activo"));
        assert_eq!(x.class,["partial","local"]);
    }
    #[test]fn decimal_byte_units_in_both_sources(){
        assert_eq!(speed(Some(1000.0)),"1 KB/s");
        assert_eq!(speed(Some(1_000_000.0)),"1 MB/s");
        assert_eq!(speed(Some(1_000_000_000.0)),"1 GB/s");
        assert_eq!(speed(Some(0.0)),"0 B/s");
        assert_eq!(speed(None),"—");
        let units=serde_json::from_str::<RateUnits>("\"bits\"").unwrap();
        for service in [true,false]{
           let obs=Observation{rx:Some(1000.0),tx:Some(1_000_000.0),units,..Default::default()};
           let row=output(obs,service);
           assert_eq!(row.text,"↓ 1 KB/s  ↑ 1 MB/s");
           assert!(row.tooltip.contains("Descarga: 1 KB/s"));
        }
        assert_eq!(serde_json::to_string(&units).unwrap(),"\"bytes\"");
    }
    #[test]fn authenticated_local_reply_is_bounded_and_schema_validated(){
        let obs=Observation{interface:Some("eth0".into()),rx:Some(123.0),tx:Some(0.0),
            tunnel:TunnelState::Detected,today:Some((100,20)),units:RateUnits::Bytes,state:Some("up".into())};
        let json=serde_json::to_string(&Reply{schema:1,observation:obs.clone()}).unwrap();
        let ok=format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{json}",json.len());
        assert_eq!(parse_reply(ok.as_bytes()),Some(obs));
        assert!(parse_reply(ok.replace("200 OK","2000 invalid").as_bytes()).is_none());
        assert!(parse_reply(ok.replace("Content-Length: ","Transfer-Encoding: ").as_bytes()).is_none());
        assert!(parse_reply(ok.replace("\"schema\":1","\"schema\":2").as_bytes()).is_none());
        assert!(parse_reply(&vec![0;MAX_RESPONSE+1]).is_none());
        assert!(from_service("192.0.2.1:8132".parse().unwrap(),"a".repeat(32).as_str()).is_none());
    }
}
