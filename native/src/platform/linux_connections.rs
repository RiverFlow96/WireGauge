//! Linux socket metadata only. No payload capture or command arguments.
use serde_json::{Value,json};
use std::{collections::{BTreeMap,BTreeSet},fs,net::{Ipv4Addr,Ipv6Addr},time::{Duration,Instant}};
fn endpoint(s:&str,v6:bool)->Option<String>{
 let(ip,port)=s.split_once(':')?;let port=u16::from_str_radix(port,16).ok()?;
 if v6{
    if ip.len()!=32{return None}
    let mut bytes=[0u8;16];for i in 0..4{let word=u32::from_str_radix(&ip[i*8..i*8+8],16).ok()?;bytes[i*4..i*4+4].copy_from_slice(&word.to_le_bytes())}
    Some(format!("[{}]:{port}",Ipv6Addr::from(bytes)))
 }else{Some(format!("{}:{port}",Ipv4Addr::from(u32::from_str_radix(ip,16).ok()?.to_le_bytes())))}
}
fn parse(text:&str,protocol:&str,v6:bool,limit:usize)->Vec<(Value,String)>{
 text.lines().skip(1).filter_map(|l|{
   let v=l.split_whitespace().collect::<Vec<_>>();if v.len()<10{return None}
   let state=match v[3]{"01"=>"ESTABLISHED","02"=>"SYN-SENT","03"=>"SYN-RECV","04"=>"FIN-WAIT-1","05"=>"FIN-WAIT-2","06"=>"TIME-WAIT","07"=>if protocol=="udp"{"UNCONN"}else{"CLOSE"},"08"=>"CLOSE-WAIT","09"=>"LAST-ACK","0A"=>"LISTEN","0B"=>"CLOSING",_=>"UNKNOWN"};
   Some((json!({"protocol":protocol,"state":state,"local":endpoint(v[1],v6)?,"peer":endpoint(v[2],v6)?,"process":"—"}),v[9].to_string()))
 }).take(limit).collect()
}
pub fn local_connections(limit:usize)->(Vec<Value>,Option<String>){
 let limit=limit.min(300);let mut values=vec![];let mut missing=0;
 for (file,proto,v6)in [("/proc/net/tcp","tcp",false),("/proc/net/tcp6","tcp",true),("/proc/net/udp","udp",false),("/proc/net/udp6","udp",true)]{
   if values.len()>=limit{break}
   match fs::read_to_string(file){Ok(s)=>values.extend(parse(&s,proto,v6,limit-values.len())),Err(_)=>missing+=1}
 }
 let wanted=values.iter().map(|(_,inode)|inode.as_str()).filter(|i|*i!="0").collect::<BTreeSet<_>>();
 let mut names:BTreeMap<String,BTreeSet<String>>=BTreeMap::new();let deadline=Instant::now()+Duration::from_secs(1);
 if let Ok(entries)=fs::read_dir("/proc"){
   'outer:for entry in entries.flatten().take(8192){
     if Instant::now()>deadline{break}
     if !entry.file_name().to_string_lossy().bytes().all(|x|x.is_ascii_digit()){continue}
     let p=entry.path();let Ok(comm)=fs::read_to_string(p.join("comm"))else{continue};
     let label: String=comm.trim().replace(['\r','\n'],"").chars().take(128).collect();
     let Ok(fds)=fs::read_dir(p.join("fd"))else{continue};
     for fd in fds.flatten().take(4096){
       if Instant::now()>deadline{break 'outer}
       let Ok(link)=fs::read_link(fd.path())else{continue};let s=link.to_string_lossy();
       if let Some(inode)=s.strip_prefix("socket:[").and_then(|s|s.strip_suffix(']')).filter(|s|wanted.contains(s)){
           names.entry(inode.into()).or_default().insert(label.clone());
       }
     }
   }
 }
 let rows=values.into_iter().map(|(mut row,inode)|{if let Some(n)=names.get(&inode){row["process"]=json!(n.iter().cloned().collect::<Vec<_>>().join(", ").chars().take(200).collect::<String>())}row}).collect();
 (rows,if missing>0{Some("Algunas tablas de sockets no están disponibles.".into())}else{None})
}
#[cfg(test)]mod tests{use super::*;#[test]fn parses_addresses(){assert_eq!(endpoint("0100007F:01BB",false).as_deref(),Some("127.0.0.1:443"));assert_eq!(endpoint("00000000000000000000000001000000:0050",true).as_deref(),Some("[::1]:80"));}}
