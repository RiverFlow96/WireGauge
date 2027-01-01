//! Read-only platform observation and the Rust backend's data contracts.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, time::Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {pub rx:u64,pub tx:u64,pub rx_packets:u64,pub tx_packets:u64,pub errors:u64,pub dropped:u64}
pub type Snapshot = BTreeMap<String,Counts>;
#[derive(Clone,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
pub struct Address {pub ip:String,pub family:String,pub prefix:Option<u8>,#[serde(skip_serializing_if="Option::is_none")]pub scope:Option<String>}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct Interface {
    pub name:String,pub display_name:String,pub kind:String,pub state:String,pub mac:String,
    pub mtu:Option<u32>,pub link_mbps:Option<u64>,pub addresses:Vec<Address>,pub gateway:Option<String>,pub default:bool,
    #[serde(flatten)]pub counts:Counts,
}
#[derive(Clone,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
pub struct NetworkInfo {
    pub interfaces:Vec<Interface>,pub recommended:Option<String>,pub tunnels:Vec<String>,
    pub route_device:Option<String>,pub dns:Vec<String>,pub warnings:Vec<String>,
}
#[derive(Clone,Debug,PartialEq,Eq,Serialize)]
pub struct Capabilities {
    pub platform:&'static str,pub counter_source:&'static str,pub interface_metadata:bool,
    pub route_lookup:bool,pub native_connections:bool,pub native_process_bytes:bool,pub native_vpn_control:bool,
    pub metadata_source:&'static str,
}
pub fn capabilities()->Capabilities {
    #[cfg(target_os="linux")]{Capabilities{platform:"linux",counter_source:"procfs",interface_metadata:true,route_lookup:true,native_connections:cfg!(feature="backend"),native_process_bytes:cfg!(feature="backend"),native_vpn_control:cfg!(feature="backend"),metadata_source:"sysfs/getifaddrs/procfs/netlink"}}
    #[cfg(target_os="windows")]{Capabilities{platform:"windows",counter_source:"GetIfTable2",interface_metadata:true,route_lookup:true,native_connections:cfg!(feature="backend"),native_process_bytes:false,native_vpn_control:false,metadata_source:"GetIfTable2/GetAdaptersAddresses/GetBestInterfaceEx"}}
    #[cfg(not(any(target_os="linux",target_os="windows")))]{Capabilities{platform:"unsupported",counter_source:"unsupported",interface_metadata:false,route_lookup:false,native_connections:false,native_process_bytes:false,native_vpn_control:false,metadata_source:"unsupported"}}
}
pub fn recommend(rows:&[Interface],route_device:Option<&str>)->Option<String>{
    let active=|r:&&Interface|r.kind!="loopback"&&matches!(r.state.as_str(),"up"|"unknown");
    let physical=|r:&&Interface|active(r)&&matches!(r.kind.as_str(),"wifi"|"ethernet");
    rows.iter().filter(physical).find(|r|r.default||Some(r.name.as_str())==route_device)
        .or_else(||rows.iter().find(physical))
        .or_else(||rows.iter().filter(active).find(|r|Some(r.name.as_str())==route_device||r.default))
        .or_else(||rows.iter().find(active)).map(|r|r.name.clone())
}
pub fn finish_info(mut rows:Vec<Interface>,route_device:Option<String>,mut dns:Vec<String>,warnings:Vec<String>)->NetworkInfo{
    rows.sort_by(|a,b|a.name.cmp(&b.name));dns.sort();dns.dedup();
    let recommended=recommend(&rows,route_device.as_deref());
    let tunnels=rows.iter().filter(|r|r.kind=="tunnel"&&matches!(r.state.as_str(),"up"|"unknown")).map(|r|r.name.clone()).collect();
    NetworkInfo{interfaces:rows,recommended,tunnels,route_device,dns,warnings}
}
#[derive(Default)]
pub struct Sampler {prev:Snapshot,last:Option<Instant>}
impl Sampler{
    pub fn render(&mut self,current:Snapshot,now:Instant,out:&mut impl io::Write)->io::Result<()>{
        if current.is_empty(){return Err(io::Error::new(io::ErrorKind::InvalidData,"no valid counters"))}
        if self.last.is_some_and(|old|now<=old){return Err(io::Error::new(io::ErrorKind::InvalidInput,"non-increasing sample time"))}
        if current.keys().any(|name|name.is_empty()||name.len()>64||name.contains('/')){return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid adapter key"))}
        let elapsed=self.last.map(|t|now.duration_since(t).as_nanos()).unwrap_or(0);
        writeln!(out,"WG1\t{elapsed}")?;
        for(name,c)in &current{
            let d=self.prev.get(name).map(|old|(c.rx.saturating_sub(old.rx),c.tx.saturating_sub(old.tx)));
            let name=name.as_bytes().iter().map(|b|format!("{b:02x}")).collect::<String>();
            let(rx,tx)=match d{Some((rx,tx))if elapsed>0=>(rx.to_string(),tx.to_string()),_=>("-".into(),"-".into())};
            writeln!(out,"{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{rx}\t{tx}",c.rx,c.tx,c.rx_packets,c.tx_packets,c.errors,c.dropped)?;
        }
        writeln!(out,"END")?;out.flush()?;self.prev=current;self.last=Some(now);Ok(())
    }
}
#[cfg(target_os="linux")]#[path="platform/linux.rs"]mod implementation;
#[cfg(target_os="windows")]#[path="platform/windows.rs"]mod implementation;
#[cfg(not(any(target_os="linux",target_os="windows")))]
mod implementation{use super::*;pub fn counters()->io::Result<Snapshot>{Err(io::Error::new(io::ErrorKind::Unsupported,"unsupported platform"))}pub fn network_info(_:Snapshot)->io::Result<NetworkInfo>{Err(io::Error::new(io::ErrorKind::Unsupported,"unsupported platform"))}}
pub use implementation::{counters,network_info};
#[cfg(test)]mod tests{
    use super::*;use std::time::Duration;
    fn fixture(rx:u64,tx:u64)->Snapshot{BTreeMap::from([("eth0".into(),Counts{rx,tx,..Default::default()})])}
    #[test]fn baseline_reset_disappearance(){
        let mut s=Sampler::default();let t=Instant::now();let mut out=vec![];
        s.render(fixture(100,200),t,&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t-\t-\nEND"));
        out.clear();s.render(fixture(120,245),t+Duration::from_secs(1),&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t20\t45\nEND"));
        out.clear();s.render(fixture(1,260),t+Duration::from_secs(2),&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t0\t15\nEND"));
        out.clear();s.render(BTreeMap::from([("eth1".into(),Counts::default())]),t+Duration::from_secs(3),&mut out).unwrap();
        out.clear();s.render(fixture(130,270),t+Duration::from_secs(4),&mut out).unwrap();assert!(String::from_utf8_lossy(&out).contains("\t-\t-\nEND"));
    }
    #[test]fn invalid_frame_leaves_baseline_and_output_untouched(){
        let t=Instant::now();let mut s=Sampler::default();let mut output=vec![];
        s.render(fixture(100,200),t,&mut output).unwrap();output.clear();
        assert!(s.render(fixture(109,210),t,&mut output).is_err());assert!(output.is_empty());
        let mut invalid=fixture(110,220);invalid.insert("z/bad".into(),Counts::default());
        assert!(s.render(invalid,t+Duration::from_secs(1),&mut output).is_err());assert!(output.is_empty());
        s.render(fixture(120,240),t+Duration::from_secs(2),&mut output).unwrap();
        assert!(String::from_utf8_lossy(&output).contains("\t20\t40\nEND"));
    }
    #[test]fn empty_sample_is_error(){assert!(Sampler::default().render(Snapshot::new(),Instant::now(),&mut vec![]).is_err())}
    fn row(name:&str,kind:&str,state:&str,default:bool)->Interface{Interface{name:name.into(),display_name:name.into(),kind:kind.into(),state:state.into(),mac:String::new(),mtu:None,link_mbps:None,addresses:vec![],gateway:None,default,counts:Counts::default()}}
    #[test]fn physical_preferred(){let v=finish_info(vec![row("tun0","tunnel","up",true),row("eth0","ethernet","up",false)],Some("tun0".into()),vec![],vec![]);assert_eq!(v.recommended.as_deref(),Some("eth0"));assert_eq!(v.route_device.as_deref(),Some("tun0"));assert_eq!(v.tunnels,["tun0"]);}
}

#[cfg(feature="backend")]pub mod store;
#[cfg(feature="backend")]pub mod monitor;
#[cfg(feature="backend")]pub mod operations;
#[cfg(target_os="linux")]#[path="platform/linux_connections.rs"]pub mod connections;

#[cfg(target_os="windows")]#[path="platform/windows_connections.rs"]pub mod connections;
#[cfg(feature="backend")]pub mod server;
#[cfg(feature="backend")]pub mod speedtest;
#[cfg(feature="backend")]pub mod capture;

#[cfg(all(feature="backend",target_os="linux"))]pub mod updater;

#[cfg(all(feature="backend",target_os="linux"))]pub mod waybar;
