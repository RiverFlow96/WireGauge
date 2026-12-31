//! Passive Windows interface observation via IP Helper.
//! No packet capture, socket probes, subprocesses, DNS lookups, or elevation.
//! The existing UI contract uses a stable GUID as the adapter key; a friendly
//! Unicode alias is exposed separately as display_name.
use crate::{finish_info, Address, Counts, Interface, NetworkInfo, Snapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    mem::{align_of, size_of},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr::{self, NonNull},
    slice,
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR},
        NetworkManagement::{
            IpHelper::{
                FreeMibTable, GetAdaptersAddresses, GetBestInterfaceEx, GetIfTable2,
                GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
                IF_TYPE_ETHERNET_CSMACD, IF_TYPE_GIGABITETHERNET, IF_TYPE_IEEE80211,
                IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
                IP_ADAPTER_DNS_SERVER_ADDRESS_XP, IP_ADAPTER_GATEWAY_ADDRESS_LH,
                IP_ADAPTER_UNICAST_ADDRESS_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
            },
            Ndis::{TUNNEL_TYPE_NONE, IfOperStatusUp, IfOperStatusDown, IfOperStatusDormant,
                IfOperStatusLowerLayerDown, IfOperStatusNotPresent, IfOperStatusTesting},
        },
        Networking::WinSock::{
            AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
        },
    },
};

const MAX_INTERFACES: usize = 4096;
const MAX_NODES: usize = 16384;
const MAX_BUFFER_BYTES: usize = 16 * 1024 * 1024;

fn invalid(context: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, context)
}
fn api_error(api: &str, code: u32) -> io::Error {
    io::Error::other(format!("{api} failed ({code}): {}", io::Error::from_raw_os_error(code as i32)))
}

/// GUID formatting is independent of a rename, reconnect, or interface-index change.
/// Fall back to a namespaced LUID only for a row with a missing GUID.
fn adapter_key(guid: GUID, luid: u64) -> String {
    if guid.data1 == 0 && guid.data2 == 0 && guid.data3 == 0 && guid.data4 == [0; 8] {
        return format!("win-luid-{luid:016x}");
    }
    let d = guid.data4;
    format!("win-{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        guid.data1, guid.data2, guid.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7])
}
fn utf16_string(data: &[u16]) -> String {
    let len = data.iter().position(|&c| c == 0).unwrap_or(data.len());
    String::from_utf16_lossy(&data[..len])
}
fn label_counts(row: &MIB_IF_ROW2) -> Counts {
    Counts {
        rx: row.InOctets,
        tx: row.OutOctets,
        rx_packets: row.InUcastPkts.saturating_add(row.InNUcastPkts),
        tx_packets: row.OutUcastPkts.saturating_add(row.OutNUcastPkts),
        errors: row.InErrors.saturating_add(row.OutErrors),
        dropped: row.InDiscards.saturating_add(row.OutDiscards),
    }
}
fn row_luid(row: &MIB_IF_ROW2) -> u64 {
    // NET_LUID is an integer/bitfield union; Value is its documented u64 form.
    unsafe { row.InterfaceLuid.Value }
}
fn row_key(row: &MIB_IF_ROW2) -> String {
    adapter_key(row.InterfaceGuid, row_luid(row))
}

struct IfTable(NonNull<MIB_IF_TABLE2>);
impl Drop for IfTable {
    fn drop(&mut self) {
        // The successful GetIfTable2 call transfers ownership of this allocation.
        unsafe { FreeMibTable(self.0.as_ptr().cast()) };
    }
}
fn interface_rows() -> io::Result<Vec<MIB_IF_ROW2>> {
    let mut raw = ptr::null_mut();
    let status = unsafe { GetIfTable2(&mut raw) };
    if status != NO_ERROR {
        return Err(api_error("GetIfTable2", status));
    }
    let table = IfTable(NonNull::new(raw).ok_or_else(|| invalid("GetIfTable2 returned null"))?);
    // The Windows SDK binding carries the padding/alignment of MIB_IF_TABLE2.
    // The documented length is NumEntries, and the table is released after copying.
    let len = unsafe { (*table.0.as_ptr()).NumEntries } as usize;
    if len > MAX_INTERFACES {
        return Err(invalid("GetIfTable2 returned excessive interface count"));
    }
    if len == 0 {
        return Ok(Vec::new());
    }
    let first = unsafe { ptr::addr_of!((*table.0.as_ptr()).Table).cast::<MIB_IF_ROW2>() };
    Ok(unsafe { slice::from_raw_parts(first, len) }.to_vec())
}

/// Collect raw, unsmoothed native u64 counters. The shared sampler detects resets.
pub fn counters() -> io::Result<Snapshot> {
    let mut out = BTreeMap::new();
    for row in interface_rows()? {
        if out.insert(row_key(&row), label_counts(&row)).is_some() {
            return Err(invalid("GetIfTable2 returned duplicate adapter identity"));
        }
    }
    if out.is_empty() {
        return Err(invalid("GetIfTable2 returned no valid interfaces"));
    }
    Ok(out)
}

/// A checked view of the API-owned linked-list storage. The caller retains this
/// allocation for the life of every pointer returned by GetAdaptersAddresses.
struct AdapterBuffer {
    words: Vec<u64>,
    len: usize,
}
impl AdapterBuffer {
    fn new(len: usize) -> io::Result<Self> {
        if !(size_of::<IP_ADAPTER_ADDRESSES_LH>()..=MAX_BUFFER_BYTES).contains(&len) {
            return Err(invalid("GetAdaptersAddresses requested invalid buffer size"));
        }
        // All SDK structs we dereference are checked for alignment below.
        if align_of::<IP_ADAPTER_ADDRESSES_LH>() > align_of::<u64>() {
            return Err(invalid("Unexpected adapter alignment"));
        }
        Ok(Self { words: vec![0; len.div_ceil(size_of::<u64>())], len })
    }
    fn raw(&mut self) -> *mut IP_ADAPTER_ADDRESSES_LH {
        self.words.as_mut_ptr().cast()
    }
    fn contains(&self, address: usize, bytes: usize, align: usize) -> bool {
        let start = self.words.as_ptr() as usize;
        let end = start.saturating_add(self.len);
        address != 0 && address >= start && address % align == 0
            && address.checked_add(bytes).is_some_and(|p| p <= end)
    }
    fn read<T: Copy>(&self, p: *const T) -> io::Result<T> {
        if !self.contains(p as usize, size_of::<T>(), align_of::<T>()) {
            return Err(invalid("GetAdaptersAddresses returned invalid record pointer"));
        }
        // SAFETY: aligned, in-bounds pointer into the still-live native buffer, to
        // an SDK C structure consisting of integer fields, unions and pointers.
        Ok(unsafe { p.read() })
    }
    fn check_record<T>(&self, p: *const T) -> io::Result<()> {
        let length = self.read(p.cast::<u32>())? as usize;
        if length < size_of::<T>() || !self.contains(p as usize, length, align_of::<T>()) {
            return Err(invalid("GetAdaptersAddresses returned truncated record"));
        }
        Ok(())
    }
    fn walk<T: Copy>(
        &self, mut p: *mut T, mut visit: impl FnMut(T) -> io::Result<*mut T>,
    ) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        while !p.is_null() {
            if seen.len() >= MAX_NODES || !seen.insert(p as usize) {
                return Err(invalid("GetAdaptersAddresses returned cyclic or excessive list"));
            }
            self.check_record(p)?;
            p = visit(self.read(p)?)?;
        }
        Ok(())
    }
}
fn adapters() -> io::Result<AdapterBuffer> {
    // MSDN recommends 15 KiB initially. Reallocation is bounded because adapter
    // configuration can change between calls, legitimately increasing size.
    let mut len = 15 * 1024usize;
    for _ in 0..4 {
        let mut buf = AdapterBuffer::new(len)?;
        let mut bytes = len as u32;
        let status = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                ptr::null(), buf.raw(), &mut bytes,
            )
        };
        if status == NO_ERROR {
            if bytes as usize > buf.len {
                return Err(invalid("GetAdaptersAddresses returned excessive length"));
            }
            return Ok(buf);
        }
        if status != ERROR_BUFFER_OVERFLOW {
            return Err(api_error("GetAdaptersAddresses", status));
        }
        let requested = bytes as usize;
        if requested <= len {
            return Err(invalid("GetAdaptersAddresses overflow did not increase size"));
        }
        len = requested;
    }
    Err(invalid("GetAdaptersAddresses buffer changed repeatedly"))
}

#[derive(Clone, Debug)]
struct SocketIp { ip: IpAddr, zone: u32 }
impl SocketIp {
    fn to_scoped_string(&self) -> String {
        if self.ip.is_ipv6() && self.zone != 0 {
            format!("{}%{}", self.ip, self.zone)
        } else {
            self.ip.to_string()
        }
    }
    fn scope(&self) -> Option<String> {
        let scope = match self.ip {
            IpAddr::V4(ip) if ip.is_loopback() => "host",
            IpAddr::V4(ip) if ip.is_link_local() => "link",
            IpAddr::V6(ip) if ip.is_loopback() => "host",
            IpAddr::V6(ip) if ip.is_unicast_link_local() => "link",
            ip if ip.is_unspecified() || ip.is_multicast() => return None,
            _ => "global",
        };
        Some(scope.to_owned())
    }
}
fn socket_ip(buf: &AdapterBuffer, address: SOCKET_ADDRESS) -> io::Result<Option<SocketIp>> {
    if address.lpSockaddr.is_null() {
        return Ok(None);
    }
    let len = usize::try_from(address.iSockaddrLength).map_err(|_| invalid("Invalid sockaddr length"))?;
    if !buf.contains(address.lpSockaddr as usize, len, align_of::<u16>()) || len < size_of::<u16>() {
        return Err(invalid("Invalid sockaddr pointer/length"));
    }
    let family = buf.read(address.lpSockaddr.cast::<u16>())?;
    if family == AF_INET {
        if len < size_of::<SOCKADDR_IN>() {
            return Err(invalid("Truncated IPv4 sockaddr"));
        }
        let sock: SOCKADDR_IN = buf.read(address.lpSockaddr.cast())?;
        // S_addr is a network-byte-order integer; use native memory bytes.
        let octets = unsafe { sock.sin_addr.S_un.S_addr }.to_ne_bytes();
        Ok(Some(SocketIp { ip: Ipv4Addr::from(octets).into(), zone: 0 }))
    } else if family == AF_INET6 {
        if len < size_of::<SOCKADDR_IN6>() {
            return Err(invalid("Truncated IPv6 sockaddr"));
        }
        let sock: SOCKADDR_IN6 = buf.read(address.lpSockaddr.cast())?;
        let octets = unsafe { sock.sin6_addr.u.Byte };
        let zone = unsafe { sock.Anonymous.sin6_scope_id };
        Ok(Some(SocketIp { ip: Ipv6Addr::from(octets).into(), zone }))
    } else {
        Ok(None) // Unsupported family, not an invented IP.
    }
}

#[derive(Default)]
struct AdapterExtra {
    addresses: Vec<Address>,
    gateways: Vec<SocketIp>,
    dns: BTreeSet<String>,
}
fn interface_extras() -> io::Result<BTreeMap<u64, AdapterExtra>> {
    let buf = adapters()?;
    let mut result = BTreeMap::new();
    let head = buf.words.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>().cast_mut();
    // An "empty" buffer still has a zero length header, not a valid record.
    if buf.read(head.cast::<u32>())? == 0 {
        return Ok(result);
    }
    buf.walk(head, |row| {
        let luid = unsafe { row.Luid.Value };
        if luid == 0 || result.contains_key(&luid) {
            return Err(invalid("GetAdaptersAddresses returned missing or duplicate adapter LUID"));
        }
        let extra = result.entry(luid).or_insert_with(AdapterExtra::default);
        buf.walk(row.FirstUnicastAddress.cast::<IP_ADAPTER_UNICAST_ADDRESS_LH>(), |ua| {
            if let Some(addr) = socket_ip(&buf, ua.Address)? {
                if !addr.ip.is_unspecified() {
                    let max = if addr.ip.is_ipv4() { 32 } else { 128 };
                    let prefix = (ua.OnLinkPrefixLength <= max).then_some(ua.OnLinkPrefixLength);
                    extra.addresses.push(Address {
                        ip: addr.to_scoped_string(),
                        family: if addr.ip.is_ipv4() { "inet" } else { "inet6" }.into(),
                        prefix, scope: addr.scope(),
                    });
                }
            }
            Ok(ua.Next)
        })?;
        buf.walk(row.FirstGatewayAddress.cast::<IP_ADAPTER_GATEWAY_ADDRESS_LH>(), |gw| {
            if let Some(addr) = socket_ip(&buf, gw.Address)? {
                if !addr.ip.is_unspecified() { extra.gateways.push(addr); }
            }
            Ok(gw.Next)
        })?;
        buf.walk(row.FirstDnsServerAddress.cast::<IP_ADAPTER_DNS_SERVER_ADDRESS_XP>(), |dns| {
            if let Some(addr) = socket_ip(&buf, dns.Address)? {
                if !addr.ip.is_unspecified() { extra.dns.insert(addr.to_scoped_string()); }
            }
            Ok(dns.Next)
        })?;
        Ok(row.Next)
    })?;
    Ok(result)
}

/// Consult the Windows route table for representative IPv4/IPv6 destinations.
/// This API does not send packets. Prefer IPv4, fallback to IPv6, just as the
/// legacy Linux route-device lookup uses a representative public address.
fn route_index() -> io::Result<u32> {
    let mut index = 0;
    let mut v4 = SOCKADDR_IN::default();
    v4.sin_family = AF_INET;
    v4.sin_addr.S_un.S_addr = u32::from_ne_bytes([1, 1, 1, 1]);
    let v4status = unsafe { GetBestInterfaceEx(ptr::addr_of!(v4).cast::<SOCKADDR>(), &mut index) };
    if v4status == NO_ERROR && index != 0 {
        return Ok(index);
    }
    let mut v6 = SOCKADDR_IN6::default();
    v6.sin6_family = AF_INET6;
    v6.sin6_addr.u.Byte = [0x26, 0x06, 0x47, 0x00, 0x47, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x11];
    let v6status = unsafe { GetBestInterfaceEx(ptr::addr_of!(v6).cast::<SOCKADDR>(), &mut index) };
    if v6status == NO_ERROR && index != 0 {
        Ok(index)
    } else {
        Err(io::Error::other(format!("GetBestInterfaceEx: no route (IPv4 {v4status}, IPv6 {v6status})")))
    }
}
fn kind(row: &MIB_IF_ROW2) -> &'static str {
    // HardwareInterface is bit 0 of InterfaceAndOperStatusFlags. Virtual VPN
    // Ethernet adapters may use ifType 6, so do not call them physical by name.
    let physical = row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
    if row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
        "loopback"
    } else if row.Type == IF_TYPE_TUNNEL || row.TunnelType != TUNNEL_TYPE_NONE {
        "tunnel"
    } else if physical && row.Type == IF_TYPE_IEEE80211 {
        "wifi"
    } else if physical && matches!(row.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_GIGABITETHERNET) {
        "ethernet"
    } else {
        "virtual"
    }
}
fn state(row: &MIB_IF_ROW2) -> &'static str {
    match row.OperStatus {
        x if x == IfOperStatusUp => "up",
        x if x == IfOperStatusDown || x == IfOperStatusLowerLayerDown || x == IfOperStatusNotPresent => "down",
        x if x == IfOperStatusDormant || x == IfOperStatusTesting => "dormant",
        _ => "unknown",
    }
}
fn metadata_row(row: &MIB_IF_ROW2, counts: Counts, extra: AdapterExtra, route: Option<u32>) -> Interface {
    let key = row_key(row);
    let alias = utf16_string(&row.Alias);
    let description = utf16_string(&row.Description);
    let display_name = if !alias.is_empty() { alias } else if !description.is_empty() { description } else { key.clone() };
    // Unknown/zero speed is not reported as a real value. The displayed scalar
    // uses the larger advertised capacity for asymmetric interfaces (not throughput).
    let speed = [row.ReceiveLinkSpeed, row.TransmitLinkSpeed].into_iter().filter(|&n| n > 0 && n != u64::MAX).max();
    let mac = row.PhysicalAddress.get(..row.PhysicalAddressLength as usize)
        .unwrap_or_default().iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");
    let gateway = extra.gateways.iter().find(|g| g.ip.is_ipv4()).or(extra.gateways.first())
        .map(SocketIp::to_scoped_string);
    Interface {
        name: key, display_name, kind: kind(row).into(), state: state(row).into(), mac,
        mtu: (row.Mtu > 0).then_some(row.Mtu),
        link_mbps: speed.map(|n| n / 1_000_000).filter(|&n| n > 0),
        addresses: extra.addresses, default: gateway.is_some() || route == Some(row.InterfaceIndex),
        gateway, counts,
    }
}

/// Join metadata by stable identity, retaining the exact counters observed for
/// the input sample; a device disappearing between API calls is never zero-filled.
pub fn network_info(snapshot: Snapshot) -> io::Result<NetworkInfo> {
    let rows = interface_rows()?;
    let mut warnings = Vec::new();
    let mut extras = match interface_extras() {
        Ok(v) => v,
        Err(e) => { warnings.push(e.to_string()); BTreeMap::new() }
    };
    let route = match route_index() {
        Ok(v) => Some(v),
        Err(e) => { warnings.push(e.to_string()); None }
    };
    let mut by_key = BTreeMap::new();
    for row in rows {
        if by_key.insert(row_key(&row), row).is_some() {
            return Err(invalid("GetIfTable2 returned duplicate adapter metadata identity"));
        }
    }
    let route_device = route.and_then(|i| {
        by_key.iter().find(|(name, row)| row.InterfaceIndex == i && snapshot.contains_key(*name)).map(|(name, _)| name.clone())
    });
    if route.is_some() && route_device.is_none() {
        warnings.push("Route adapter was absent from the sample".into());
    }
    let mut interfaces = Vec::new();
    let mut dns = BTreeSet::new();
    for (name, counts) in snapshot {
        if let Some(row) = by_key.get(&name) {
            if name.starts_with("win-luid-") {
                warnings.push(format!("{name}: adapter has no interface GUID; identity may change"));
            }
            let extra = extras.remove(&row_luid(row)).unwrap_or_default();
            dns.extend(extra.dns.iter().cloned());
            interfaces.push(metadata_row(row, counts, extra, route));
        } else {
            warnings.push(format!("{name}: adapter metadata disappeared after sampling"));
            interfaces.push(Interface {
                display_name: name.clone(), name, kind: "virtual".into(), state: "unknown".into(),
                mac: String::new(), mtu: None, link_mbps: None, addresses: Vec::new(), gateway: None,
                default: false, counts,
            });
        }
    }
    Ok(finish_info(interfaces, route_device, dns.into_iter().collect(), warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;

    fn row() -> MIB_IF_ROW2 {
        let mut row = MIB_IF_ROW2::default();
        row.InterfaceGuid = GUID { data1: 0xaabbccdd, data2: 0xeeff, data3: 0x1122, data4: [1,2,3,4,5,6,7,8] };
        row.InterfaceLuid = NET_LUID_LH { Value: 9 };
        row.InterfaceIndex = 12;
        row
    }
    #[test] fn adapter_guid_survives_alias_and_ifindex_change() {
        let mut row = row();
        let a = row_key(&row);
        row.InterfaceIndex = 99;
        row.Alias[0] = b'X' as u16;
        assert_eq!(row_key(&row), a);
        assert_eq!(a, "win-aabbccdd-eeff-1122-0102-030405060708");
    }
    #[test] fn counters_preserve_large_values_and_packet_totals() {
        let mut row = row();
        row.InOctets = u64::MAX - 2;
        row.OutOctets = (1u64 << 48) + 5;
        row.InUcastPkts = 40;
        row.InNUcastPkts = 2;
        row.OutUcastPkts = 21;
        row.OutNUcastPkts = 9;
        row.InErrors = 3;
        row.OutErrors = 7;
        row.InDiscards = 11;
        row.OutDiscards = 13;
        let c = label_counts(&row);
        assert_eq!(c.rx, u64::MAX - 2); assert_eq!(c.tx, (1u64 << 48) + 5);
        assert_eq!(c.rx_packets, 42); assert_eq!(c.tx_packets, 30);
        assert_eq!(c.errors, 10); assert_eq!(c.dropped, 24);
    }
    #[test] fn virtual_ethernet_is_not_reported_as_physical() {
        let mut row = row();
        row.Type = IF_TYPE_ETHERNET_CSMACD;
        assert_eq!(kind(&row), "virtual");
        row.InterfaceAndOperStatusFlags._bitfield = 1;
        assert_eq!(kind(&row), "ethernet");
        row.Type = IF_TYPE_IEEE80211;
        assert_eq!(kind(&row), "wifi");
        row.Type = IF_TYPE_TUNNEL;
        assert_eq!(kind(&row), "tunnel");
    }
    #[test] fn aliases_preserve_unicode_and_mac_length_is_bounded() {
        let mut row = row();
        let alias: Vec<u16> = "Wi-Fi 漢字".encode_utf16().collect();
        row.Alias[..alias.len()].copy_from_slice(&alias);
        row.PhysicalAddressLength = 1000;
        let m = metadata_row(&row, Counts::default(), AdapterExtra::default(), None);
        assert_eq!(m.display_name, "Wi-Fi 漢字");
        assert!(m.mac.is_empty());
        assert_eq!(m.link_mbps, None);
    }
    // Executes only when the test binary actually runs on Windows (a cross-check
    // merely type-checks it). No internet, capture or special privilege required.
    #[test] fn native_interface_snapshot_round_trips() {
        let observed = counters().expect("GetIfTable2 native interface snapshot");
        assert!(!observed.is_empty());
        let info = network_info(observed.clone()).expect("Windows native metadata");
        assert_eq!(info.interfaces.len(), observed.len());
        for iface in info.interfaces {
            assert_eq!(Some(&iface.counts), observed.get(&iface.name));
        }
    }
    #[test] fn adapter_buffer_rejects_outside_unaligned_and_truncated_records() {
        let mut buf = AdapterBuffer::new(15 * 1024).unwrap();
        let p = buf.raw();
        assert!(buf.check_record(p).is_err());
        assert!(buf.read::<u64>(ptr::null()).is_err());
        assert!(buf.read::<u64>(p.cast::<u8>().wrapping_add(1).cast()).is_err());
        assert!(buf.read::<u64>(p.cast::<u8>().wrapping_add(buf.len).cast()).is_err());
    }
}
