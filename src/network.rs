use std::{ffi::OsString, mem::MaybeUninit, net::Ipv4Addr, os::windows::ffi::OsStringExt, ptr};
use windows_sys::Win32::{
    Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR},
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{AF_INET, IpDadStatePreferred, SOCKADDR_IN},
};

#[derive(Clone)]
pub(crate) struct Address {
    pub(crate) ip: Ipv4Addr,
    pub(crate) name: String,
    prefix: u8,
    priority: u8,
}

impl Address {
    pub(crate) fn broadcast(&self) -> Option<Ipv4Addr> {
        (1..=30).contains(&self.prefix).then(|| {
            let host_mask = u32::MAX >> self.prefix;
            Ipv4Addr::from(u32::from(self.ip) | host_mask)
        })
    }
}

pub(crate) fn addresses() -> Vec<Address> {
    let flags = GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER
        | GAA_FLAG_INCLUDE_GATEWAYS;
    let mut bytes = 15_000;
    for _ in 0..3 {
        let count = (bytes as usize).div_ceil(size_of::<IP_ADAPTER_ADDRESSES_LH>());
        let mut buffer = vec![MaybeUninit::<IP_ADAPTER_ADDRESSES_LH>::uninit(); count];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // The API owns the list layout. All pointers remain valid while buffer is alive.
        let result =
            unsafe { GetAdaptersAddresses(AF_INET.into(), flags, ptr::null(), first, &mut bytes) };
        if result == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if result != NO_ERROR {
            break;
        }
        let mut addresses = Vec::new();
        unsafe {
            let mut next = first;
            while let Some(adapter) = next.as_ref() {
                next = adapter.Next;
                if adapter.OperStatus != IfOperStatusUp
                    || adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK
                {
                    continue;
                }
                let priority = match (adapter.IfType, adapter.FirstGatewayAddress.is_null()) {
                    (IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211, false) => 0,
                    (IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211, true) => 1,
                    _ => 2,
                };
                let name = if adapter.FriendlyName.is_null() {
                    "Network adapter".to_owned()
                } else {
                    let len = (0..)
                        .take_while(|&i| *adapter.FriendlyName.add(i) != 0)
                        .count();
                    OsString::from_wide(std::slice::from_raw_parts(adapter.FriendlyName, len))
                        .to_string_lossy()
                        .into_owned()
                };
                let mut unicast = adapter.FirstUnicastAddress;
                while let Some(entry) = unicast.as_ref() {
                    unicast = entry.Next;
                    let raw = entry.Address.lpSockaddr;
                    if entry.DadState != IpDadStatePreferred
                        || raw.is_null()
                        || entry.Address.iSockaddrLength < size_of::<SOCKADDR_IN>() as i32
                        || (*raw).sa_family != AF_INET
                    {
                        continue;
                    }
                    let ip = Ipv4Addr::from(
                        (*raw.cast::<SOCKADDR_IN>())
                            .sin_addr
                            .S_un
                            .S_addr
                            .to_ne_bytes(),
                    );
                    if !ip.is_unspecified() && !ip.is_loopback() {
                        addresses.push(Address {
                            ip,
                            name: name.clone(),
                            prefix: entry.OnLinkPrefixLength,
                            priority,
                        });
                    }
                }
            }
        }
        addresses.sort_by_key(|address| (address.ip.is_link_local(), address.priority));
        return addresses;
    }
    Vec::new()
}
pub(crate) mod discovery;
