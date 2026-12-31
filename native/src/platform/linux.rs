use super::*;
use std::{ffi::CStr,fs,net::{IpAddr,Ipv4Addr,Ipv6Addr},path::Path};
fn parse(input:&str)->Snapshot{
 input.lines().skip(2).filter_map(|line|{
  let(name,raw)=line.rsplit_once(':')?;let name=name.trim();
  if name.is_empty()||name.len()>64||name.contains('/'){return None}
  let v=raw.split_whitespace().map(str::parse::<u64>).collect::<Result<Vec<_>,_>>().ok()?;
  if v.len()<16{return None}
  Some((name.to_string(),Counts{rx:v[0],tx:v[8],rx_packets:v[1],tx_packets:v[9],errors:v[2].saturating_add(v[10]),dropped:v[3].saturating_add(v[11])}))
 }).collect()
}
pub fn counters()->io::Result<Snapshot>{let v=parse(&fs::read_to_string("/proc/net/dev")?);if v.is_empty(){Err(io::Error::new(io::ErrorKind::InvalidData,"no valid counters"))}else{Ok(v)}}
fn text(p:&Path)->String{fs::read_to_string(p).unwrap_or_default().trim().into()}
fn kind(name:&str,p:&Path)->String{
 let lower=name.to_ascii_lowercase();
 if name=="lo"{return "loopback".into()}
 if ["killintrf","leakintrf","killswitch"].iter().any(|x|lower.contains(x)){return "virtual".into()}
 if p.join("tun_flags").exists()||["tun","tap","wg","proton","pvpn","ppp","tailscale","zt","vpn"].iter().any(|x|lower.starts_with(x)){return "tunnel".into()}
 if p.join("wireless").exists()||lower.starts_with("wl"){return "wifi".into()}
 if p.join("device").exists(){return "ethernet".into()}
 "virtual".into()
}
fn mask_prefix(bytes:&[u8])->Option<u8>{
 let mut n=0u8;let mut zero=false;
 for b in bytes{for i in (0..8).rev(){let bit=b&(1<<i)!=0;if bit&&zero{return None}if bit{n+=1}else{zero=true}}}Some(n)
}
unsafe fn address(p:*const libc::sockaddr)->Option<IpAddr>{
 if p.is_null(){return None}
 match (*p).sa_family as i32{
  libc::AF_INET=>{let x=&*(p as *const libc::sockaddr_in);Some(IpAddr::V4(Ipv4Addr::from(x.sin_addr.s_addr.to_ne_bytes())))},
  libc::AF_INET6=>{let x=&*(p as *const libc::sockaddr_in6);Some(IpAddr::V6(Ipv6Addr::from(x.sin6_addr.s6_addr)))},
  _=>None
 }
}
fn addresses()->io::Result<BTreeMap<String,Vec<Address>>>{
 struct Guard(*mut libc::ifaddrs);impl Drop for Guard{fn drop(&mut self){unsafe{libc::freeifaddrs(self.0)}}}
 let mut ptr=std::ptr::null_mut();if unsafe{libc::getifaddrs(&mut ptr)}!=0{return Err(io::Error::last_os_error())}
 let _guard=Guard(ptr);let mut out:BTreeMap<String,Vec<Address>>=BTreeMap::new();let mut count=0;
 while !ptr.is_null()&&count<8192{
  count+=1;let a=unsafe{&*ptr};ptr=a.ifa_next;
  if a.ifa_name.is_null(){continue}
  let name=unsafe{CStr::from_ptr(a.ifa_name)}.to_string_lossy().into_owned();
  if let Some(ip)=unsafe{address(a.ifa_addr)}{
   let prefix=match unsafe{address(a.ifa_netmask)}{Some(IpAddr::V4(v))=>mask_prefix(&v.octets()),Some(IpAddr::V6(v))=>mask_prefix(&v.octets()),None=>None};
   let family=if ip.is_ipv4(){"inet"}else{"inet6"};
   out.entry(name).or_default().push(Address{ip:ip.to_string(),family:family.into(),prefix,scope:None});
  }
 }
 Ok(out)
}
fn routes(raw:&str)->BTreeMap<String,(u64,Option<String>)>{
 let mut result=BTreeMap::new();
 for line in raw.lines().skip(1){
  let v=line.split_whitespace().collect::<Vec<_>>();
  if v.len()<8||v[1]!="00000000"||v[7]!="00000000"{continue}
  let Some(flags)=u32::from_str_radix(v[3],16).ok()else{continue};if flags&1==0{continue}
  let Some(metric)=v[6].parse::<u64>().ok()else{continue};
  let gateway=u32::from_str_radix(v[2],16).ok().filter(|x|*x!=0).map(|x|Ipv4Addr::from(x.to_le_bytes()).to_string());
  if result.get(v[0]).map(|(old,_)|metric<*old).unwrap_or(true){result.insert(v[0].into(),(metric,gateway));}
 }result
}
fn routes6(raw:&str)->BTreeMap<String,(u64,Option<String>)>{
 let mut result=BTreeMap::new();
 for line in raw.lines(){let v=line.split_whitespace().collect::<Vec<_>>();
  if v.len()<10||v[0]!="00000000000000000000000000000000"||v[1]!="00"{continue}
  let Some(flags)=u32::from_str_radix(v[8],16).ok()else{continue};if flags&1==0||flags&0x200!=0{continue}
  let Some(metric)=u64::from_str_radix(v[5],16).ok()else{continue};
  let gateway=u128::from_str_radix(v[4],16).ok().filter(|x|*x!=0).map(|x|Ipv6Addr::from(x).to_string());
  if result.get(v[9]).map(|(old,_)|metric<*old).unwrap_or(true){result.insert(v[9].into(),(metric,gateway));}
 }result
}

fn route_oif(reply:&[u8])->Option<u32>{
 let mut offset=0;
 while offset+16<=reply.len(){
  let len=u32::from_ne_bytes(reply[offset..offset+4].try_into().ok()?)as usize;
  if len<16||len>reply.len()-offset{return None}
  let typ=u16::from_ne_bytes(reply[offset+4..offset+6].try_into().ok()?);
  let seq=u32::from_ne_bytes(reply[offset+8..offset+12].try_into().ok()?);
  if seq==1&&typ==2{return None} // NLMSG_ERROR
  if seq==1&&typ==24&&len>=28{ // RTM_NEWROUTE
   let mut attr=offset+28;let end=offset+len;
   while attr+4<=end{
    let n=u16::from_ne_bytes(reply[attr..attr+2].try_into().ok()?)as usize;
    let kind=u16::from_ne_bytes(reply[attr+2..attr+4].try_into().ok()?)&0x3fff;
    if n<4||n>end-attr{return None}
    if kind==4&&n>=8{return Some(u32::from_ne_bytes(reply[attr+4..attr+8].try_into().ok()?))}
    attr+=(n+3)&!3;
   }
  }
  offset+=(len+3)&!3;
 }
 None
}
fn lookup_route(family:u8,dst:&[u8])->Option<String>{
 use std::os::fd::{AsRawFd,FromRawFd,OwnedFd};
 let fd=unsafe{libc::socket(libc::AF_NETLINK,libc::SOCK_RAW|libc::SOCK_CLOEXEC,libc::NETLINK_ROUTE)};
 if fd<0{return None}
 let sock=unsafe{OwnedFd::from_raw_fd(fd)};
 // Read-only local routing query to the kernel; no network packets are sent.
 let mut address:libc::sockaddr_nl=unsafe{std::mem::zeroed()};
 address.nl_family=libc::AF_NETLINK as u16;
 let addr=&address as *const _ as *const libc::sockaddr;
 let size=std::mem::size_of::<libc::sockaddr_nl>()as libc::socklen_t;
 if unsafe{libc::bind(sock.as_raw_fd(),addr,size)}!=0{return None}
 let timeout=libc::timeval{tv_sec:0,tv_usec:300_000};
 if unsafe{libc::setsockopt(sock.as_raw_fd(),libc::SOL_SOCKET,libc::SO_RCVTIMEO,&timeout as *const _ as *const libc::c_void,std::mem::size_of_val(&timeout)as libc::socklen_t)}!=0{return None}
 let n=16+12+4+dst.len();let mut request=Vec::with_capacity(n);
 request.extend_from_slice(&(n as u32).to_ne_bytes());request.extend_from_slice(&26u16.to_ne_bytes());request.extend_from_slice(&1u16.to_ne_bytes());
 request.extend_from_slice(&1u32.to_ne_bytes());request.extend_from_slice(&0u32.to_ne_bytes());
 request.extend_from_slice(&[family,(dst.len()*8)as u8,0,0,0,0,0,0]);request.extend_from_slice(&0u32.to_ne_bytes());
 request.extend_from_slice(&((4+dst.len())as u16).to_ne_bytes());request.extend_from_slice(&1u16.to_ne_bytes());request.extend_from_slice(dst);
 if unsafe{libc::sendto(sock.as_raw_fd(),request.as_ptr()as *const libc::c_void,request.len(),0,addr,size)}!=request.len()as isize{return None}
 let mut reply=[0u8;16384];let mut from:libc::sockaddr_nl=unsafe{std::mem::zeroed()};let mut from_len=size;
 let len=unsafe{libc::recvfrom(sock.as_raw_fd(),reply.as_mut_ptr()as *mut libc::c_void,reply.len(),0,&mut from as *mut _ as *mut libc::sockaddr,&mut from_len)};
 if len<=0||from.nl_pid!=0||from.nl_family!=libc::AF_NETLINK as u16||from_len<size{return None}
 let index=route_oif(&reply[..len as usize])?;
 let mut name=[0 as libc::c_char;libc::IF_NAMESIZE];
 if unsafe{libc::if_indextoname(index,name.as_mut_ptr())}.is_null(){return None}
 Some(unsafe{CStr::from_ptr(name.as_ptr())}.to_string_lossy().into_owned())
}
pub fn network_info(snapshot:Snapshot)->io::Result<NetworkInfo>{
 let mut warnings=Vec::new();
 let route_device=lookup_route(libc::AF_INET as u8,&[1,1,1,1]).or_else(||lookup_route(libc::AF_INET6 as u8,&[0x26,0x06,0x47,0x00,0x47,0x00,0,0,0,0,0,0,0,0,0x11,0x11])).filter(|n|snapshot.contains_key(n));
 if route_device.is_none(){warnings.push("No se pudo determinar la ruta local; no se presupone un túnel.".into());}
 let a=addresses().unwrap_or_else(|_|{warnings.push("Interface addresses unavailable.".into());BTreeMap::new()});
 let v4=fs::read_to_string("/proc/net/route").map(|s|routes(&s)).unwrap_or_else(|_|{warnings.push("IPv4 default routes unavailable.".into());BTreeMap::new()});
 let v6=fs::read_to_string("/proc/net/ipv6_route").map(|s|routes6(&s)).unwrap_or_default();
 let rows=snapshot.into_iter().map(|(name,counts)|{
  let p=Path::new("/sys/class/net").join(&name);
  let state=text(&p.join("operstate"));let gateway=v4.get(&name).and_then(|r|r.1.clone()).or_else(||v6.get(&name).and_then(|r|r.1.clone()));
  Interface{display_name:name.clone(),kind:kind(&name,&p),state:if state.is_empty(){"unknown".into()}else{state},mac:text(&p.join("address")),
   mtu:text(&p.join("mtu")).parse().ok(),link_mbps:text(&p.join("speed")).parse::<u64>().ok().filter(|v|*v>0),
   addresses:a.get(&name).cloned().unwrap_or_default(),gateway,default:v4.contains_key(&name)||v6.contains_key(&name),counts,name}
 }).collect();
 let dns=match fs::read_to_string("/etc/resolv.conf"){Ok(s)=>s.lines().filter_map(|l|{let mut w=l.split_whitespace();if w.next()?=="nameserver"{w.next()?.parse::<IpAddr>().ok().map(|x|x.to_string())}else{None}}).collect(),Err(_)=>{warnings.push("DNS metadata unavailable.".into());vec![]}};
 Ok(finish_info(rows,route_device,dns,warnings))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn proc_parse(){let x=parse("h\nh\neth0: 123 10 2 3 0 0 0 0 456 20 4 5 0 0 0 0\nbad: no");assert_eq!(x["eth0"],Counts{rx:123,tx:456,rx_packets:10,tx_packets:20,errors:6,dropped:8});assert_eq!(x.len(),1)}
 #[test]fn netlink_route_reply_bounds(){let mut msg=vec![0u8;36];msg[..4].copy_from_slice(&36u32.to_ne_bytes());msg[4..6].copy_from_slice(&24u16.to_ne_bytes());msg[8..12].copy_from_slice(&1u32.to_ne_bytes());msg[28..30].copy_from_slice(&8u16.to_ne_bytes());msg[30..32].copy_from_slice(&4u16.to_ne_bytes());msg[32..36].copy_from_slice(&9u32.to_ne_bytes());assert_eq!(route_oif(&msg),Some(9));assert_eq!(route_oif(&msg[..22]),None);msg[28..30].copy_from_slice(&0u16.to_ne_bytes());assert_eq!(route_oif(&msg),None);}
 #[test]fn default_routes(){let r=routes("head\neth0 00000000 0102A8C0 0003 0 0 100 00000000\neth0 00000000 0101A8C0 0003 0 0 50 00000000");assert_eq!(r["eth0"],(50,Some("192.168.1.1".into())));assert_eq!(mask_prefix(&[255,255,255,0]),Some(24));assert_eq!(mask_prefix(&[255,0,255,0]),None);}
}
