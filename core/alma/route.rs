use std::{net::Ipv4Addr, ptr};
use windows_sys::Win32::{
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{AF_INET, SOCKADDR_INET},
};

fn name(value: &[u16]) -> String {
    String::from_utf16_lossy(value.split(|&c| c == 0).next().unwrap_or_default())
}

fn choose(
    rows: &[MIB_IF_ROW2],
    best: u32,
    mut source: impl FnMut(u32) -> Option<Ipv4Addr>,
) -> Option<Ipv4Addr> {
    let active = rows.iter().filter(|r| r.OperStatus == IfOperStatusUp);
    let vpn = active.clone().find(|r| r.InterfaceIndex == best)?;
    if !name(&vpn.Alias).eq_ignore_ascii_case("happ-xray")
        && !name(&vpn.Description).eq_ignore_ascii_case("Happ Tunnel")
    {
        return None;
    }
    // Bit 0 of InterfaceAndOperStatusFlags is HardwareInterface.
    active
        .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0 && r.InterfaceIndex != best)
        .find_map(|r| source(r.InterfaceIndex))
}

pub(super) fn fallback_for_happ(destination: Ipv4Addr) -> Option<Ipv4Addr> {
    let ip = u32::from_ne_bytes(destination.octets());
    let mut best = 0;
    let mut table = ptr::null_mut();
    // Windows owns the variable-length table until FreeMibTable. Only copy out an IP.
    unsafe {
        if GetBestInterface(ip, &mut best) != 0 || GetIfTable2(&mut table) != 0 {
            return None;
        }
        let rows = std::slice::from_raw_parts(
            ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let result = choose(rows, best, |index| {
            let mut dest: SOCKADDR_INET = std::mem::zeroed();
            dest.Ipv4.sin_family = AF_INET;
            dest.Ipv4.sin_addr.S_un.S_addr = ip;
            let mut route = std::mem::zeroed();
            let mut src: SOCKADDR_INET = std::mem::zeroed();
            if GetBestRoute2(
                ptr::null(),
                index,
                ptr::null(),
                &dest,
                0,
                &mut route,
                &mut src,
            ) != 0
                || src.si_family != AF_INET
                || route.InterfaceIndex != index
            {
                return None;
            }
            let addr = Ipv4Addr::from(src.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes());
            (!addr.is_unspecified() && !addr.is_link_local()).then_some(addr)
        });
        FreeMibTable(table.cast());
        result
    }
}

#[test]
fn only_override_happ_with_connected_hardware() {
    let mut rows: [MIB_IF_ROW2; 2] = unsafe { std::mem::zeroed() };
    rows[0].Alias[..9].copy_from_slice(&"happ-xray".encode_utf16().collect::<Vec<_>>());
    rows[0].InterfaceIndex = 1;
    rows[0].OperStatus = IfOperStatusUp;
    rows[1].InterfaceIndex = 2;
    rows[1].Type = IF_TYPE_ETHERNET_CSMACD;
    rows[1].OperStatus = IfOperStatusUp;
    let addr = Some(Ipv4Addr::new(192, 0, 2, 1));
    assert_eq!(choose(&rows, 1, |_| addr), None);
    rows[1].InterfaceAndOperStatusFlags._bitfield = 1;
    assert_eq!(choose(&rows, 1, |_| addr), addr);
    assert_eq!(choose(&rows, 2, |_| addr), None);
    assert_eq!(choose(&rows, 1, |_| None), None);
    rows[1].Type = 71; // Wi-Fi
    assert_eq!(choose(&rows, 1, |_| addr), addr);
    rows[1].OperStatus = 2;
    assert_eq!(choose(&rows, 1, |_| addr), None);
}
