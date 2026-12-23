//! How the PC is connected to the network (ADR 0009). The calls may wait on Windows' network
//! services: make them from a worker thread that has entered an
//! [`Apartment`](crate::shell::Apartment). The callbacks come on threads of Windows' own.

use std::ffi::c_void;

use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    GetNetworkConnectivityHint, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_WWANPP,
    IF_TYPE_WWANPP2, IP_ADAPTER_ADDRESSES_LH, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
    NotifyIpInterfaceChange, NotifyNetworkConnectivityHintChange,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager};
use windows::Win32::Networking::WinSock::{
    AF_UNSPEC, NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintInternetAccess,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

use crate::error::Context;
use crate::signal::Signal;
use crate::{Error, Result};

/// The most adapters looked at; far past any real PC.
const MAX_ADAPTERS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Wired,
    WiFi,
    Cellular,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub link: Link,
    /// Windows reached the internet through it.
    pub internet: bool,
    /// As Windows calls the network, when it says.
    pub name: Option<String>,
}

/// The network the PC is on; `None` when it is on none.
pub fn current() -> Result<Option<Network>> {
    let Some((link, adapter)) = best_adapter()? else {
        return Ok(None);
    };
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: `hint` is a valid out pointer.
    let status = unsafe { GetNetworkConnectivityHint(&mut hint) };
    status.ok().context("read the network's state")?;
    Ok(Some(Network {
        link,
        internet: hint.ConnectivityLevel == NetworkConnectivityLevelHintInternetAccess,
        name: name_of(&adapter),
    }))
}

/// The adapter that is up, has a way out and is preferred by Windows among those, with its id.
/// Tunnels and virtual adapters are left out: they run over one of these.
fn best_adapter() -> Result<Option<(Link, String)>> {
    const LIST: &str = "list the network adapters";
    let flags = GAA_FLAG_INCLUDE_GATEWAYS
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER;
    // What Microsoft suggests to start with; the call says when it is too little.
    let mut size = 16 * 1024u32;
    let mut memory: Vec<u64> = Vec::new();
    for _ in 0..4 {
        memory.resize((size as usize).div_ceil(size_of::<u64>()), 0);
        let list = memory.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the buffer is aligned for the structure and at least `size` bytes long.
        let status = unsafe {
            GetAdaptersAddresses(u32::from(AF_UNSPEC.0), flags, None, Some(list), &mut size)
        };
        if status == ERROR_SUCCESS.0 {
            return Ok(best_of(list));
        }
        if status != ERROR_BUFFER_OVERFLOW.0 {
            // No adapter has an address: there is no network.
            return Ok(None);
        }
    }
    Err(Error::from_code(LIST, ERROR_BUFFER_OVERFLOW.to_hresult()))
}

/// `list` is null or the first adapter of a list `GetAdaptersAddresses` filled, still in memory.
fn best_of(list: *const IP_ADAPTER_ADDRESSES_LH) -> Option<(Link, String)> {
    let mut best: Option<(u32, Link, String)> = None;
    let mut next = list;
    for _ in 0..MAX_ADAPTERS {
        // SAFETY: null, or an entry of the list, whose memory the caller keeps.
        let Some(adapter) = (unsafe { next.as_ref() }) else {
            break;
        };
        next = adapter.Next;
        let link = match adapter.IfType {
            IF_TYPE_ETHERNET_CSMACD => Link::Wired,
            IF_TYPE_IEEE80211 => Link::WiFi,
            IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => Link::Cellular,
            _ => continue,
        };
        if adapter.OperStatus != IfOperStatusUp || adapter.FirstGatewayAddress.is_null() {
            continue;
        }
        let metric = adapter.Ipv4Metric.min(adapter.Ipv6Metric);
        if best.as_ref().is_none_or(|&(other, _, _)| metric < other) {
            // SAFETY: a NUL-terminated string in the list's memory: the adapter's id in braces.
            let id = unsafe { adapter.AdapterName.to_string() }.unwrap_or_default();
            best = Some((metric, link, id));
        }
    }
    best.map(|(_, link, id)| (link, id))
}

/// What Windows calls the network behind the adapter with this id.
fn name_of(adapter: &str) -> Option<String> {
    let adapter = adapter.trim_matches(['{', '}']);
    // SAFETY: plain activation; the caller entered an apartment.
    let manager: INetworkListManager =
        unsafe { CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL) }.ok()?;
    // SAFETY: a query on a live interface.
    let connections = unsafe { manager.GetNetworkConnections() }.ok()?;
    for _ in 0..MAX_ADAPTERS {
        let mut next = [None];
        // SAFETY: room for the one connection asked for; the count is not needed.
        unsafe { connections.Next(&mut next, None) }.ok()?;
        let [Some(connection)] = next else {
            return None;
        };
        // SAFETY: a query on a live interface.
        let id = unsafe { connection.GetAdapterId() }.ok()?;
        if !format!("{id:?}").eq_ignore_ascii_case(adapter) {
            continue;
        }
        // SAFETY: as above.
        let network = unsafe { connection.GetNetwork() }.ok()?;
        // SAFETY: as above.
        let name = unsafe { network.GetName() }.ok()?;
        let name = String::from_utf16_lossy(&name);
        return (!name.trim().is_empty()).then_some(name);
    }
    None
}

/// Raises a signal when the PC's connection may have changed. Stops when dropped.
#[derive(Debug)]
pub struct NetworkWatch {
    registered: Vec<HANDLE>,
    /// What the callbacks are given; freed after they are cancelled.
    _signal: Box<Signal>,
}

impl NetworkWatch {
    pub fn new(signal: Signal) -> Result<Self> {
        const WATCH: &str = "watch the network";
        let signal = Box::new(signal);
        let context = std::ptr::from_ref::<Signal>(&signal).cast::<c_void>();
        let mut watch = Self {
            registered: Vec::new(),
            _signal: signal,
        };
        let mut handle = HANDLE::default();
        // SAFETY: `context` points into the box the returned value owns; dropping it cancels
        // the callback, which waits for one in progress, before the box is freed.
        unsafe {
            NotifyNetworkConnectivityHintChange(
                Some(connectivity_changed),
                Some(context),
                0,
                &mut handle,
            )
        }
        .ok()
        .context(WATCH)?;
        watch.registered.push(handle);
        let mut handle = HANDLE::default();
        // SAFETY: as above.
        unsafe {
            NotifyIpInterfaceChange(
                AF_UNSPEC,
                Some(interface_changed),
                Some(context),
                0,
                &mut handle,
            )
        }
        .ok()
        .context(WATCH)?;
        watch.registered.push(handle);
        Ok(watch)
    }
}

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        for &handle in &self.registered {
            // SAFETY: registered in `new` and cancelled once, not from a callback.
            let _ = unsafe { CancelMibChangeNotify2(handle) };
        }
    }
}

unsafe extern "system" fn connectivity_changed(
    context: *const c_void,
    _: NL_NETWORK_CONNECTIVITY_HINT,
) {
    // SAFETY: the signal given at registration, alive until the callback is cancelled.
    unsafe { &*context.cast::<Signal>() }.raise();
}

unsafe extern "system" fn interface_changed(
    context: *const c_void,
    _: *const MIB_IPINTERFACE_ROW,
    _: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: as above.
    unsafe { &*context.cast::<Signal>() }.raise();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Apartment;

    #[test]
    fn the_network_can_be_read() {
        let _apartment = Apartment::enter().unwrap();
        // Which one depends on the machine; a name is never empty.
        if let Some(network) = current().unwrap() {
            assert!(network.name.is_none_or(|name| !name.trim().is_empty()));
        }
    }
}
