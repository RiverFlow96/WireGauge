//! Passive Windows TCP/UDP endpoint enumeration through IP Helper.
//! Like the existing Linux connection table, this exposes endpoint metadata only.
//! No per-process bytes, payload, DNS lookups, packet sends, or process arguments.
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io,
    mem::{align_of, offset_of, size_of},
    net::{Ipv4Addr, Ipv6Addr},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR, HANDLE},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable,
        MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
        MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID,
        MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
    },
    Networking::WinSock::{AF_INET, AF_INET6},
    System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
};

const MAX_ROWS: usize = 300;
const MAX_TABLE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct EndpointRow {
    protocol: &'static str,
    state: &'static str,
    local: String,
    peer: String,
    pid: u32,
}

/// Windows stores the port in network byte order in the low 16 bits of a DWORD.
fn port(value: u32) -> u16 {
    u16::from_be(value as u16)
}
fn endpoint4(address: u32, raw_port: u32) -> String {
    format!("{}:{}", Ipv4Addr::from(address.to_ne_bytes()), port(raw_port))
}
fn endpoint6(address: [u8; 16], scope: u32, raw_port: u32) -> String {
    let ip = Ipv6Addr::from(address);
    if scope == 0 {
        format!("[{ip}]:{}", port(raw_port))
    } else {
        format!("[{ip}%{scope}]:{}", port(raw_port))
    }
}
fn tcp_state(state: u32) -> &'static str {
    // MIB_TCP_STATE_* constants from iphlpapi.h. Retain established ss-style names.
    match state {
        1 => "CLOSED", 2 => "LISTEN", 3 => "SYN-SENT", 4 => "SYN-RECV",
        5 => "ESTAB", 6 => "FIN-WAIT-1", 7 => "FIN-WAIT-2", 8 => "CLOSE-WAIT",
        9 => "CLOSING", 10 => "LAST-ACK", 11 => "TIME-WAIT", 12 => "DELETE-TCB",
        _ => "UNKNOWN",
    }
}
fn tcp4(row: MIB_TCPROW_OWNER_PID) -> EndpointRow {
    EndpointRow {
        protocol: "tcp", state: tcp_state(row.dwState),
        local: endpoint4(row.dwLocalAddr, row.dwLocalPort),
        peer: if row.dwState == 2 { "—".into() } else { endpoint4(row.dwRemoteAddr, row.dwRemotePort) },
        pid: row.dwOwningPid,
    }
}
fn tcp6(row: MIB_TCP6ROW_OWNER_PID) -> EndpointRow {
    EndpointRow {
        protocol: "tcp", state: tcp_state(row.dwState),
        local: endpoint6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort),
        peer: if row.dwState == 2 { "—".into() } else {
            endpoint6(row.ucRemoteAddr, row.dwRemoteScopeId, row.dwRemotePort)
        },
        pid: row.dwOwningPid,
    }
}
fn udp4(row: MIB_UDPROW_OWNER_PID) -> EndpointRow {
    // The native UDP owner-PID table contains only the local bound endpoint.
    // Connectedness and a remote endpoint cannot be inferred from this API.
    EndpointRow { protocol: "udp", state: "—", local: endpoint4(row.dwLocalAddr, row.dwLocalPort),
        peer: "—".into(), pid: row.dwOwningPid }
}
fn udp6(row: MIB_UDP6ROW_OWNER_PID) -> EndpointRow {
    EndpointRow { protocol: "udp", state: "—",
        local: endpoint6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort),
        peer: "—".into(), pid: row.dwOwningPid }
}

fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }

/// Parse the flexible table header using SDK-derived offsets. Validate the
/// declared total before reading even the small visible subset. The allocation
/// is u32-aligned; all four owner-PID structs contain only integer/byte fields.
fn parse_rows<T: Copy>(
    words: &[u32], len: usize, offset: usize, limit: usize,
) -> io::Result<Vec<T>> {
    if len < size_of::<u32>() || len > words.len().saturating_mul(size_of::<u32>()) {
        return Err(invalid("truncated endpoint header"));
    }
    let count = words[0] as usize;
    let total = count.checked_mul(size_of::<T>()).and_then(|bytes| offset.checked_add(bytes));
    if offset < size_of::<u32>() || total.is_none_or(|n| n > len) {
        return Err(invalid("truncated endpoint rows"));
    }
    let read_count = count.min(limit.min(MAX_ROWS));
    if read_count == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: bounds were checked for all rows, API structures are Copy and
    // their fields accept any integer/byte bit pattern. read_unaligned protects
    // against any stricter row alignment than the underlying u32 allocation.
    let start = words.as_ptr().cast::<u8>();
    Ok((0..read_count).map(|i| unsafe {
        ptr::read_unaligned(start.add(offset + i * size_of::<T>()).cast::<T>())
    }).collect())
}
fn table<T: Copy>(
    api_name: &str, offset: usize, limit: usize,
    query: impl Fn(*mut core::ffi::c_void, *mut u32) -> u32,
) -> io::Result<Vec<T>> {
    if align_of::<T>() > align_of::<u32>() {
        return Err(invalid("unexpected endpoint row alignment"));
    }
    let mut len = 4096;
    for _ in 0..4 {
        if !(size_of::<u32>()..=MAX_TABLE_BYTES).contains(&len) {
            return Err(invalid("endpoint table buffer exceeds limit"));
        }
        let mut words = vec![0u32; len.div_ceil(size_of::<u32>())];
        let mut bytes = len as u32;
        let result = query(words.as_mut_ptr().cast(), &mut bytes);
        if result == NO_ERROR {
            if bytes as usize > len {
                return Err(invalid("endpoint API reported oversized successful response"));
            }
            return parse_rows(&words, bytes as usize, offset, limit);
        }
        if result != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::other(format!("{api_name} failed ({result}): {}", io::Error::from_raw_os_error(result as i32))));
        }
        if bytes as usize <= len {
            return Err(invalid("endpoint API requested insufficient buffer without growing it"));
        }
        len = bytes as usize;
    }
    Err(invalid("endpoint table changed repeatedly"))
}
fn tcp4_rows(limit: usize) -> io::Result<Vec<EndpointRow>> {
    table::<MIB_TCPROW_OWNER_PID>("GetExtendedTcpTable IPv4", offset_of!(MIB_TCPTABLE_OWNER_PID, table), limit,
        |p,n| unsafe { GetExtendedTcpTable(p,n,0,AF_INET as u32,TCP_TABLE_OWNER_PID_ALL,0) })
        .map(|rows| rows.into_iter().map(tcp4).collect())
}
fn tcp6_rows(limit: usize) -> io::Result<Vec<EndpointRow>> {
    table::<MIB_TCP6ROW_OWNER_PID>("GetExtendedTcpTable IPv6", offset_of!(MIB_TCP6TABLE_OWNER_PID, table), limit,
        |p,n| unsafe { GetExtendedTcpTable(p,n,0,AF_INET6 as u32,TCP_TABLE_OWNER_PID_ALL,0) })
        .map(|rows| rows.into_iter().map(tcp6).collect())
}
fn udp4_rows(limit: usize) -> io::Result<Vec<EndpointRow>> {
    table::<MIB_UDPROW_OWNER_PID>("GetExtendedUdpTable IPv4", offset_of!(MIB_UDPTABLE_OWNER_PID, table), limit,
        |p,n| unsafe { GetExtendedUdpTable(p,n,0,AF_INET as u32,UDP_TABLE_OWNER_PID,0) })
        .map(|rows| rows.into_iter().map(udp4).collect())
}
fn udp6_rows(limit: usize) -> io::Result<Vec<EndpointRow>> {
    table::<MIB_UDP6ROW_OWNER_PID>("GetExtendedUdpTable IPv6", offset_of!(MIB_UDP6TABLE_OWNER_PID, table), limit,
        |p,n| unsafe { GetExtendedUdpTable(p,n,0,AF_INET6 as u32,UDP_TABLE_OWNER_PID,0) })
        .map(|rows| rows.into_iter().map(udp6).collect())
}

struct ProcessHandle(HANDLE);
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // Only constructed for a successful, owned OpenProcess handle.
        unsafe { CloseHandle(self.0) };
    }
}
fn basename(data: &[u16]) -> Option<String> {
    let tail = data.rsplit(|&c| c == b'\\' as u16 || c == b'/' as u16).next()?;
    // Keep only the image's basename; do not retain the path or command line.
    let name: String = String::from_utf16_lossy(tail).chars().filter(|c| !c.is_control()).take(200).collect();
    (!name.is_empty()).then_some(name)
}
fn process_name(pid: u32) -> Option<String> {
    if pid == 0 { return None; }
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() { return None; }
    let handle = ProcessHandle(raw);
    // Windows maximum extended path length is ~32K UTF-16 code units.
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
        return None; // Protected or exited processes are normal; no elevation.
    }
    basename(buffer.get(..len as usize)?)
}
fn encode(row: EndpointRow, names: &mut BTreeMap<u32, Option<String>>) -> Value {
    let image = names.entry(row.pid).or_insert_with(|| process_name(row.pid));
    let process = image.clone().unwrap_or_else(|| if row.pid == 0 { "—".into() } else { format!("PID {}",row.pid) });
    json!({ "protocol": row.protocol, "state": row.state, "local": row.local, "peer": row.peer,
        "process": process, "pid": if row.pid==0 { None } else { Some(row.pid) } })
}
/// Return a balanced, bounded selection of IPv4/IPv6 TCP/UDP rows and a clear
/// partial-error indicator. PID labels are best effort: a process can exit or
/// a PID be recycled after collection, and protected images are inaccessible.
pub fn local_connections(limit: usize) -> (Vec<Value>, Option<String>) {
    let limit = limit.min(MAX_ROWS);
    if limit == 0 { return (Vec::new(), None); }
    let mut errors = Vec::new();
    let mut tables = Vec::new();
    for rows in [tcp4_rows(limit),tcp6_rows(limit),udp4_rows(limit),udp6_rows(limit)] {
        match rows {
            Ok(rows) => tables.push(rows.into_iter()),
            Err(error) => errors.push(error.to_string()),
        }
    }
    // Round-robin so a busy IPv4 TCP table cannot hide all UDP/IPv6 endpoints.
    let mut output = Vec::new();
    let mut names = BTreeMap::new();
    while output.len() < limit {
        let before = output.len();
        for table in &mut tables {
            if output.len() == limit { break; }
            if let Some(row) = table.next() { output.push(encode(row, &mut names)); }
        }
        if output.len() == before { break; }
    }
    let error = (!errors.is_empty()).then(|| format!("Conexiones Windows: {}", errors.join("; ")));
    (output,error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn network_order_ipv4_ports_and_tcp_state() {
        let row = tcp4(MIB_TCPROW_OWNER_PID{
            dwLocalAddr: u32::from_ne_bytes([10,0,0,1]),dwLocalPort: 5050u16.to_be() as u32,
            dwRemoteAddr: u32::from_ne_bytes([203,0,113,2]),dwRemotePort: 443u16.to_be() as u32,
            dwState:5,dwOwningPid:123,
        });
        assert_eq!(row.local,"10.0.0.1:5050");
        assert_eq!(row.peer,"203.0.113.2:443");
        assert_eq!(row.state,"ESTAB");
        assert_eq!(row.pid,123);
    }
    #[test] fn udp_peer_is_not_invented_and_ipv6_scope_is_visible() {
        let ip: Ipv6Addr = "fe80::1".parse().unwrap();
        let row = udp6(MIB_UDP6ROW_OWNER_PID {
            ucLocalAddr: ip.octets(),dwLocalScopeId:13,dwLocalPort:5353u16.to_be() as u32,dwOwningPid:100,
        });
        assert_eq!(row.local,"[fe80::1%13]:5353");
        assert_eq!(row.peer,"—");
        assert_eq!(row.state,"—");
    }
    #[test] fn listening_peer_not_misreported() {
        let mut r=MIB_TCPROW_OWNER_PID::default();r.dwState=2;
        assert_eq!(tcp4(r).peer,"—");
    }
    #[test] fn invalid_and_truncated_table_bounds() {
        let off=offset_of!(MIB_TCPTABLE_OWNER_PID,table);
        assert!(parse_rows::<MIB_TCPROW_OWNER_PID>(&[u32::MAX,0],8,off,3).is_err());
        assert!(parse_rows::<MIB_TCPROW_OWNER_PID>(&[1,0],8,off,3).is_err());
        assert!(parse_rows::<MIB_TCPROW_OWNER_PID>(&[],0,off,0).is_err());
        assert_eq!(parse_rows::<MIB_TCPROW_OWNER_PID>(&[0],4,off,1).unwrap().len(),0);
    }
    // Real native-runtime test for Windows CI. Bind only loopback; no traffic
    // is sent and no privileged capture is started.
    #[test] fn native_tables_include_current_loopback_bindings() {
        let tcp=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let udp=std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let tcp_local=tcp.local_addr().unwrap().to_string();
        let udp_local=udp.local_addr().unwrap().to_string();
        let pid=std::process::id();
        for _ in 0..8 {
            let t=tcp4_rows(MAX_ROWS).expect("native GetExtendedTcpTable");
            let u=udp4_rows(MAX_ROWS).expect("native GetExtendedUdpTable");
            if t.iter().any(|r|r.local==tcp_local && r.pid==pid && r.state=="LISTEN")
                && u.iter().any(|r|r.local==udp_local && r.pid==pid) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("Windows owner-PID tables did not include temporary loopback bindings");
    }
    #[test] fn process_label_contains_only_basename() {
        let p:Vec<_>=r"C:\Users\Secret\Programs\client.exe".encode_utf16().collect();
        assert_eq!(basename(&p).as_deref(),Some("client.exe"));
        assert_eq!(basename(&[]),None);
    }
}
