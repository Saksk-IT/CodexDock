//! Only the hop from our Mihomo to a public proxy server may need a NIC.
//! A second Mihomo can otherwise capture this connection through its own TUN.
//! Never modify Windows routes, DNS or the allowlist of local clients.
use serde_json::Value;
use std::{
    net::{IpAddr, SocketAddr},
    ptr,
};
use windows::Win32::{
    Foundation::ERROR_SUCCESS,
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{ADDRESS_FAMILY, AF_INET, AF_INET6, SOCKADDR_INET},
};

fn server_ip(node: &Value) -> Option<IpAddr> {
    // Never perform an extra DNS query or override LAN and loopback routes.
    let ip: IpAddr = node.get("server")?.as_str()?.parse().ok()?;
    let public = match ip {
        IpAddr::V4(v) => {
            let [a, b, ..] = v.octets();
            a != 0
                && a < 224
                && !v.is_loopback()
                && !v.is_private()
                && !v.is_link_local()
                && !v.is_documentation()
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(v) => {
            v.octets()[0] & 0xe0 == 0x20 && v.octets()[..4] != [0x20, 0x01, 0x0d, 0xb8]
        }
    };
    public.then_some(ip)
}

fn text(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

fn adapter(index: u32) -> Option<MIB_IF_ROW2> {
    let mut nic = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    unsafe { GetIfEntry2(&mut nic) }.ok().ok()?;
    (nic.OperStatus == IfOperStatusUp).then_some(nic)
}

fn clash_tun(nic: &MIB_IF_ROW2) -> bool {
    // Do not infer a Clash tunnel from a route metric, Wintun or a VPN alone.
    let desc = text(&nic.Description).to_ascii_lowercase();
    desc == "meta tunnel" || desc.starts_with("meta tunnel #")
}

fn physical(nic: &MIB_IF_ROW2) -> bool {
    // The low bit is MIB_IF_ROW2::HardwareInterface.
    nic.InterfaceAndOperStatusFlags._bitfield & 1 != 0
        && matches!(
            nic.Type,
            IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211 | IF_TYPE_WWANPP | IF_TYPE_WWANPP2
        )
}

struct Routes(*mut MIB_IPFORWARD_TABLE2);

impl Drop for Routes {
    fn drop(&mut self) {
        unsafe { FreeMibTable(self.0.cast()) }
    }
}

fn default_uplink(family: ADDRESS_FAMILY) -> Option<String> {
    let mut table = ptr::null_mut();
    unsafe { GetIpForwardTable2(family, &mut table) }
        .ok()
        .ok()?;
    if table.is_null() {
        return None;
    }
    let table = Routes(table);
    // IP Helper owns the variable-length array until FreeMibTable.
    let rows = unsafe {
        std::slice::from_raw_parts(
            ptr::addr_of!((*table.0).Table).cast::<MIB_IPFORWARD_ROW2>(),
            (*table.0).NumEntries as usize,
        )
    };
    let mut best: Option<(u64, u32, String)> = None;
    for route in rows {
        if route.DestinationPrefix.PrefixLength != 0
            || route.Loopback.as_bool()
            || route.ValidLifetime == 0
        {
            continue;
        }
        let Some(nic) = adapter(route.InterfaceIndex) else {
            continue;
        };
        if clash_tun(&nic) {
            continue;
        }
        // Leave routing to Windows if another VPN also owns a default route.
        if !physical(&nic) {
            return None;
        }
        let mut link = MIB_IPINTERFACE_ROW {
            Family: family,
            InterfaceIndex: route.InterfaceIndex,
            ..Default::default()
        };
        if unsafe { GetIpInterfaceEntry(&mut link) } != ERROR_SUCCESS || !link.Connected.as_bool() {
            continue;
        }
        let cost = u64::from(route.Metric) + u64::from(link.Metric);
        let candidate = (cost, route.InterfaceIndex, text(&nic.Alias));
        if best.as_ref().is_none_or(|old| &candidate < old) {
            best = Some(candidate);
        }
    }
    best.map(|(_, _, alias)| alias)
        .filter(|name| !name.is_empty())
}

pub(super) fn for_server(node: &Value) -> Option<String> {
    let ip = server_ip(node)?;
    let address = SOCKADDR_INET::from(SocketAddr::new(ip, 0));
    let mut index = 0;
    if unsafe { GetBestInterfaceEx(ptr::from_ref(&address).cast(), &mut index) } != ERROR_SUCCESS.0
        || !clash_tun(&adapter(index)?)
    {
        return None;
    }
    default_uplink(if ip.is_ipv4() { AF_INET } else { AF_INET6 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn never_reroute_local_private_or_fake_addresses() {
        for address in [
            "localhost",
            "host.invalid",
            "127.0.0.1",
            "10.0.0.3",
            "192.168.2.1",
            "100.64.0.2",
            "198.18.0.3",
            "::1",
            "fe80::1",
            "fd00::2",
            "2001:db8::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(server_ip(&json!({"server":address})).is_none(), "{address}");
        }
        for address in ["1.1.1.1", "2606:4700:4700::1111"] {
            assert!(server_ip(&json!({"server":address})).is_some());
        }
    }

    #[test]
    fn only_recognize_meta_tunnel_and_hardware_uplinks() {
        for (name, expected) in [
            ("Meta Tunnel", true),
            ("Meta Tunnel #2", true),
            ("Wintun", false),
            ("WireGuard Tunnel", false),
            ("Ethernet", false),
            ("My Meta Tunnel", false),
        ] {
            let mut nic = MIB_IF_ROW2::default();
            for (out, code) in nic.Description.iter_mut().zip(name.encode_utf16()) {
                *out = code;
            }
            assert_eq!(clash_tun(&nic), expected);
            assert!(!physical(&nic));
        }
        let mut nic = MIB_IF_ROW2 {
            Type: IF_TYPE_IEEE80211,
            ..Default::default()
        };
        assert!(!physical(&nic));
        nic.InterfaceAndOperStatusFlags._bitfield = 1;
        assert!(physical(&nic));
        nic.Type = IF_TYPE_SOFTWARE_LOOPBACK;
        assert!(!physical(&nic));
    }
}
