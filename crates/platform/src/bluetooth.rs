//! Bluetooth devices that connect, and what Windows knows about them (ADR 0025).

use std::ffi::c_void;
use std::mem::offset_of;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use domain::devices::{APPLE, Kind};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementScanParameters,
    BluetoothLEAdvertisementWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::DataReader;
use windows::Win32::Devices::Bluetooth::{
    BTH_HCI_EVENT_INFO, GUID_BLUETOOTH_HCI_EVENT, GUID_BTHPORT_DEVICE_INTERFACE,
    HCI_CONNNECTION_TYPE_SCO,
};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_GETIDLIST_FILTER_ENUMERATOR, CM_Get_DevNode_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPROP_TYPE_BOOLEAN, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT16,
    DEVPROP_TYPE_UINT32, DEVPROPTYPE,
};
use windows::Win32::Foundation::{DEVPROPKEY, ERROR_SUCCESS, HANDLE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{
    DBT_CUSTOMEVENT, DBT_DEVICEARRIVAL, DBT_DEVICEQUERYREMOVE, DBT_DEVICEQUERYREMOVEFAILED,
    DBT_DEVICEREMOVECOMPLETE, DBT_DEVICEREMOVEPENDING, DBT_DEVTYP_DEVICEINTERFACE,
    DBT_DEVTYP_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W, DEV_BROADCAST_HANDLE,
    DEVICE_NOTIFY_WINDOW_HANDLE, HDEVNOTIFY, RegisterDeviceNotificationW,
    UnregisterDeviceNotification,
};
use windows::core::{GUID, HSTRING, PCWSTR, w};

use crate::Result;
use crate::error::Context;
use crate::handle::OwnedHandle;
use crate::window::WindowRef;

/// What a [`ConnectionWatch`] tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluetoothNotice {
    /// The device with this address connected. Not every one is a device of the user's.
    Connected(u64),
    Disconnected(u64),
    /// A Bluetooth adapter came: [`ConnectionWatch::open`].
    AdapterCame,
    /// An adapter is about to go: [`ConnectionWatch::close`], or it cannot.
    AdapterLeaves,
}

/// Reports [`Event::Bluetooth`](crate::window::Event::Bluetooth) while it exists. Nothing is
/// asked of the adapter: its driver tells of connections.
#[derive(Debug)]
pub struct ConnectionWatch {
    window: WindowRef,
    adapters: Vec<Adapter>,
    /// Hears of adapters that come.
    _arrivals: Notification,
}

impl ConnectionWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_classguid: GUID_BTHPORT_DEVICE_INTERFACE,
            ..Default::default()
        };
        // SAFETY: the filter is of the kind and size it says.
        let arrivals = unsafe { Notification::new(window, (&raw const filter).cast()) }?;
        let mut watch = Self {
            window,
            adapters: Vec::new(),
            _arrivals: arrivals,
        };
        watch.open();
        Ok(watch)
    }

    /// Listens to the adapters there are now.
    pub fn open(&mut self) {
        self.close();
        self.adapters = interfaces(&GUID_BTHPORT_DEVICE_INTERFACE)
            .iter()
            .filter_map(|path| Adapter::open(self.window, path).ok())
            .collect();
    }

    pub fn close(&mut self) {
        self.adapters.clear();
    }

    /// How many adapters it listens to.
    #[must_use]
    pub fn adapters(&self) -> usize {
        self.adapters.len()
    }
}

#[derive(Debug)]
struct Adapter {
    /// Dropped before the handle it is for.
    _events: Notification,
    _handle: OwnedHandle,
}

impl Adapter {
    fn open(window: WindowRef, path: &HSTRING) -> Result<Self> {
        // SAFETY: a path Windows gave; no access is asked for, which hearing events does not
        // need.
        let handle = unsafe {
            CreateFileW(
                path,
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .context("open the Bluetooth adapter")?;
        // SAFETY: opened just now and closed by nobody else.
        let handle = unsafe { OwnedHandle::new(handle) };
        let filter = DEV_BROADCAST_HANDLE {
            dbch_size: size_of::<DEV_BROADCAST_HANDLE>() as u32,
            dbch_devicetype: DBT_DEVTYP_HANDLE.0,
            dbch_handle: handle.raw(),
            ..Default::default()
        };
        // SAFETY: the filter is of the kind and size it says, with a live handle.
        let events = unsafe { Notification::new(window, (&raw const filter).cast()) }?;
        Ok(Self {
            _events: events,
            _handle: handle,
        })
    }
}

/// A registration for `WM_DEVICECHANGE`, undone on drop.
#[derive(Debug)]
struct Notification(HDEVNOTIFY);

impl Notification {
    /// # Safety
    ///
    /// `filter` points to an initialized `DEV_BROADCAST` structure.
    unsafe fn new(window: WindowRef, filter: *const c_void) -> Result<Self> {
        // SAFETY: a live window of this thread; the filter is the caller's promise.
        unsafe {
            RegisterDeviceNotificationW(
                HANDLE(window.hwnd().0),
                filter,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        }
        .map(Self)
        .context("listen to Bluetooth")
    }
}

impl Drop for Notification {
    fn drop(&mut self) {
        // SAFETY: registered in `new` and undone once.
        let _ = unsafe { UnregisterDeviceNotification(self.0) };
    }
}

/// What a `WM_DEVICECHANGE` tells, if it is about Bluetooth.
///
/// # Safety
///
/// `lparam` is that of such a message: null, or a structure that begins with its size and kind.
pub(crate) unsafe fn notice(wparam: WPARAM, lparam: LPARAM) -> Option<BluetoothNotice> {
    const DATA: usize = offset_of!(DEV_BROADCAST_HANDLE, dbch_data);
    let what = wparam.0 as u32;
    if !(DBT_DEVICEARRIVAL..=DBT_CUSTOMEVENT).contains(&what) || lparam.0 == 0 {
        return None;
    }
    // SAFETY: the caller's promise; these messages have the header.
    let size: u32 = unsafe { read(lparam, offset_of!(DEV_BROADCAST_HANDLE, dbch_size)) };
    // SAFETY: as above.
    let kind: u32 = unsafe { read(lparam, offset_of!(DEV_BROADCAST_HANDLE, dbch_devicetype)) };
    if kind == DBT_DEVTYP_DEVICEINTERFACE.0 {
        return (what == DBT_DEVICEARRIVAL).then_some(BluetoothNotice::AdapterCame);
    }
    if kind != DBT_DEVTYP_HANDLE.0 {
        return None;
    }
    match what {
        DBT_DEVICEQUERYREMOVE | DBT_DEVICEREMOVEPENDING | DBT_DEVICEREMOVECOMPLETE => {
            Some(BluetoothNotice::AdapterLeaves)
        }
        DBT_DEVICEQUERYREMOVEFAILED => Some(BluetoothNotice::AdapterCame),
        DBT_CUSTOMEVENT if size as usize >= DATA + size_of::<BTH_HCI_EVENT_INFO>() => {
            // SAFETY: the structure is of this kind and, by its own size, at least this large.
            let event: GUID =
                unsafe { read(lparam, offset_of!(DEV_BROADCAST_HANDLE, dbch_eventguid)) };
            if event != GUID_BLUETOOTH_HCI_EVENT {
                return None;
            }
            // SAFETY: this event carries this structure, within the size checked above.
            let info: BTH_HCI_EVENT_INFO = unsafe { read(lparam, DATA) };
            // A voice channel comes on top of a connection.
            if u32::from(info.connectionType) == HCI_CONNNECTION_TYPE_SCO {
                return None;
            }
            Some(if info.connected == 0 {
                BluetoothNotice::Disconnected(info.bthAddress)
            } else {
                BluetoothNotice::Connected(info.bthAddress)
            })
        }
        _ => None,
    }
}

/// # Safety
///
/// `lparam` points to a structure that has a `T`, valid with any bits, `offset` bytes in.
unsafe fn read<T: Copy>(lparam: LPARAM, offset: usize) -> T {
    let at = (lparam.0 as *const u8).wrapping_add(offset).cast::<T>();
    // SAFETY: the caller's promise.
    unsafe { at.read_unaligned() }
}

/// A device paired with this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub kind: Kind,
    /// The numbers of the maker and the product, when the device gives them.
    pub product: Option<(u16, u16)>,
    pub connected: bool,
    /// In percent. For some devices it is what they last said.
    pub battery: Option<u8>,
}

const NAME: DEVPROPKEY = key(0xa45c254e_df1c_4efd_8020_67d146a850e0, 14);
const CONNECTED: DEVPROPKEY = key(0x83da6326_97a6_4088_9453_a1923f573b29, 15);
const BATTERY: DEVPROPKEY = key(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5, 2);
const VENDOR: DEVPROPKEY = key(0x2bd67d8b_8beb_48d5_87e0_6cda3428040a, 7);
const PRODUCT: DEVPROPKEY = key(0x2bd67d8b_8beb_48d5_87e0_6cda3428040a, 8);
const CLASS: DEVPROPKEY = key(0x2bd67d8b_8beb_48d5_87e0_6cda3428040a, 10);

const fn key(group: u128, pid: u32) -> DEVPROPKEY {
    DEVPROPKEY {
        fmtid: GUID::from_u128(group),
        pid,
    }
}

/// Looks the device with this address up among the paired ones. `None` for any other. Takes some
/// milliseconds, so call it from a thread that may wait.
#[must_use]
pub fn device(address: u64) -> Option<Device> {
    let address = format!("{address:012X}");
    let mut nodes = Vec::new();
    let mut found = None;
    for enumerator in ["BTHENUM", "BTHLE", "BTHLEDevice"] {
        for id in device_ids(enumerator) {
            let upper = id.to_ascii_uppercase();
            if !upper.contains(&address) {
                continue;
            }
            let Some(node) = node(&id) else { continue };
            if upper.contains(r"\DEV_") {
                found = Some(node);
            }
            nodes.push(node);
        }
    }
    let device = found?;
    let class = number(device, &CLASS).map_or(Kind::Other, Kind::from_class);
    Some(Device {
        name: text(device, &NAME)?,
        kind: if class == Kind::Other {
            appearance(&address).map_or(Kind::Other, Kind::from_appearance)
        } else {
            class
        },
        product: product(device),
        connected: number(device, &CONNECTED) == Some(1),
        // Headsets have it at the service that told it.
        battery: nodes
            .iter()
            .find_map(|&node| number(node, &BATTERY))
            .and_then(|percent| u8::try_from(percent).ok())
            .filter(|percent| *percent <= 100),
    })
}

/// The appearance of a Bluetooth Low Energy device, which Windows keeps only in the registry of its
/// Bluetooth driver.
fn appearance(address: &str) -> Option<u16> {
    let path = format!(
        r"SYSTEM\CurrentControlSet\Services\BTHPORT\Parameters\Devices\{}",
        address.to_ascii_lowercase()
    );
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: strings that outlive the call, and a buffer of the size given.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            w!("LEAppearance"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (read == ERROR_SUCCESS).then(|| u16::try_from(value).ok())?
}

fn product(node: u32) -> Option<(u16, u16)> {
    let read = |key| number(node, key).and_then(|value| u16::try_from(value).ok());
    Some((read(&VENDOR)?, read(&PRODUCT)?))
}

fn node(id: &str) -> Option<u32> {
    let mut node = 0;
    // SAFETY: a valid out pointer and a string that outlives the call.
    let found =
        unsafe { CM_Locate_DevNodeW(&mut node, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL) };
    (found == CR_SUCCESS).then_some(node)
}

/// A property and its type; `None` when there is none or it is longer than any read here.
fn property(node: u32, key: &DEVPROPKEY) -> Option<(DEVPROPTYPE, Vec<u8>)> {
    let mut kind = DEVPROPTYPE::default();
    let mut value = vec![0; 512];
    let mut size = value.len() as u32;
    // SAFETY: valid out pointers, and a buffer of the size given.
    let read = unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(value.as_mut_ptr()), &mut size, 0)
    };
    if read != CR_SUCCESS {
        return None;
    }
    value.truncate(size as usize);
    Some((kind, value))
}

/// A number, or 1 for true. Windows' "true" here is a byte of ones.
fn number(node: u32, key: &DEVPROPKEY) -> Option<u32> {
    let (kind, value) = property(node, key)?;
    match (kind, value.as_slice()) {
        (DEVPROP_TYPE_BOOLEAN, [one]) => Some(u32::from(*one != 0)),
        (DEVPROP_TYPE_BYTE, [one]) => Some(u32::from(*one)),
        (DEVPROP_TYPE_UINT16, &[a, b]) => Some(u32::from(u16::from_le_bytes([a, b]))),
        (DEVPROP_TYPE_UINT32, &[a, b, c, d]) => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

fn text(node: u32, key: &DEVPROPKEY) -> Option<String> {
    let (kind, value) = property(node, key)?;
    if kind != DEVPROP_TYPE_STRING {
        return None;
    }
    let units: Vec<u16> = value
        .as_chunks()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit))
        .collect();
    strings(&units).into_iter().next()
}

/// The devices one part of Windows has made, those not there now included.
fn device_ids(enumerator: &str) -> Vec<String> {
    let filter = HSTRING::from(enumerator);
    let mut length = 0;
    // SAFETY: a valid out pointer and a string that outlives the call.
    let sized = unsafe {
        CM_Get_Device_ID_List_SizeW(&mut length, &filter, CM_GETIDLIST_FILTER_ENUMERATOR)
    };
    if sized != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0; length as usize];
    // SAFETY: the buffer is as long as the call is told. One that came meanwhile makes it fail.
    let read =
        unsafe { CM_Get_Device_ID_ListW(&filter, &mut list, CM_GETIDLIST_FILTER_ENUMERATOR) };
    if read == CR_SUCCESS {
        strings(&list)
    } else {
        Vec::new()
    }
}

fn interfaces(class: &GUID) -> Vec<HSTRING> {
    let mut length = 0;
    // SAFETY: valid pointers; no device id means all devices.
    let sized = unsafe {
        CM_Get_Device_Interface_List_SizeW(
            &mut length,
            class,
            PCWSTR::null(),
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if sized != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0; length as usize];
    // SAFETY: as above, with a buffer as long as the call is told.
    let read = unsafe {
        CM_Get_Device_Interface_ListW(
            class,
            PCWSTR::null(),
            &mut list,
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if read != CR_SUCCESS {
        return Vec::new();
    }
    strings(&list).iter().map(HSTRING::from).collect()
}

/// The strings in a list where a zero ends each.
fn strings(list: &[u16]) -> Vec<String> {
    list.split(|&unit| unit == 0)
        .filter(|one| !one.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Listens for `length` to what Apple's devices nearby send to everyone, and gives each message to
/// `hear` with its strength in dBm, until that returns false. Only listens: nothing is sent. Call
/// it from a thread of its own.
pub fn hear_apple(length: Duration, mut hear: impl FnMut(&[u8], i16) -> bool) -> Result<()> {
    const DOING: &str = "listen to Bluetooth messages";
    let _apartment = Multithreaded::enter()?;
    let (tell, told) = mpsc::sync_channel(64);
    let watcher = BluetoothLEAdvertisementWatcher::new().context(DOING)?;
    // Missing before Windows 11 22H2: then it only hears less.
    let _ = BluetoothLEAdvertisementScanParameters::LowLatency()
        .and_then(|often| watcher.SetScanParameters(&often));
    let handler = TypedEventHandler::new(
        move |_, message: windows::core::Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
            if let Some(message) = message.as_ref() {
                let strength = message.RawSignalStrengthInDBm()?;
                for part in message
                    .Advertisement()?
                    .GetManufacturerDataByCompanyId(APPLE)?
                {
                    let reader = DataReader::FromBuffer(&part.Data()?)?;
                    let mut data = vec![0; reader.UnconsumedBufferLength()? as usize];
                    reader.ReadBytes(&mut data)?;
                    // Full: another one comes soon.
                    let _ = tell.try_send((data, strength));
                }
            }
            Ok(())
        },
    );
    let token = watcher.Received(&handler).context(DOING)?;
    let started = watcher.Start().context(DOING);
    let end = Instant::now() + length;
    while started.is_ok()
        && let Ok((data, strength)) =
            told.recv_timeout(end.saturating_duration_since(Instant::now()))
    {
        if !hear(&data, strength) {
            break;
        }
    }
    // Fails only when it has stopped by itself, as when Bluetooth was turned off.
    let _ = watcher.Stop();
    let _ = watcher.RemoveReceived(token);
    started
}

/// COM for a thread without windows.
struct Multithreaded;

impl Multithreaded {
    fn enter() -> Result<Self> {
        // SAFETY: balanced in `drop`, on the same thread: the value never leaves its function.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .context("start COM")?;
        Ok(Self)
    }
}

impl Drop for Multithreaded {
    fn drop(&mut self) {
        // SAFETY: balances the call in `enter`.
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_address_is_no_device() {
        assert_eq!(device(0x0000_0000_0001), None);
    }

    #[test]
    fn lists_end_with_two_zeros() {
        let list: Vec<u16> = "a\0bc\0\0".encode_utf16().collect();
        assert_eq!(strings(&list), ["a", "bc"]);
    }

    #[test]
    #[ignore = "listens for some seconds and needs AirPods nearby"]
    fn airpods_nearby_tell_their_charge() {
        let mut heard = 0;
        hear_apple(Duration::from_secs(6), |data, strength| {
            if let Some((model, charges)) = domain::devices::airpods_charges(data) {
                heard += 1;
                println!("{model:04x} {strength} dBm {charges:?}");
            }
            heard < 12
        })
        .unwrap();
        assert!(heard > 0);
    }

    #[test]
    #[ignore = "needs paired devices"]
    fn paired_devices_are_found_by_their_address() {
        let ids: Vec<_> = ["BTHENUM", "BTHLE"].map(device_ids).concat();
        for id in ids.iter().map(|id| id.to_ascii_uppercase()) {
            if let Some((_, rest)) = id.split_once(r"\DEV_")
                && let Ok(address) = u64::from_str_radix(&rest[..12], 16)
            {
                let found = device(address).unwrap();
                assert!(!found.name.is_empty());
                println!(
                    "{:?} {:x?} connected {} battery {:?}",
                    found.kind, found.product, found.connected, found.battery
                );
            }
        }
    }

    /// A message with room for its data, as Windows sends it.
    #[repr(C, align(8))]
    struct Message([u8; 96]);

    fn message(kind: u32, event: GUID, info: BTH_HCI_EVENT_INFO, size: u32) -> Message {
        let mut message = Message([0; 96]);
        let head = DEV_BROADCAST_HANDLE {
            dbch_size: size,
            dbch_devicetype: kind,
            dbch_eventguid: event,
            ..Default::default()
        };
        let at = message.0.as_mut_ptr();
        // SAFETY: the buffer is aligned and larger than the structure.
        unsafe { at.cast::<DEV_BROADCAST_HANDLE>().write(head) };
        // SAFETY: the data ends well within the buffer.
        let data = unsafe { at.add(offset_of!(DEV_BROADCAST_HANDLE, dbch_data)) };
        // SAFETY: as above.
        unsafe { data.cast::<BTH_HCI_EVENT_INFO>().write_unaligned(info) };
        message
    }

    fn told(what: u32, message: &Message) -> Option<BluetoothNotice> {
        let lparam = LPARAM(message.0.as_ptr() as isize);
        // SAFETY: the message has the header and the data its size says.
        unsafe { notice(WPARAM(what as usize), lparam) }
    }

    #[test]
    fn connections_are_read_from_messages_large_enough() {
        let info = |connected, kind| BTH_HCI_EVENT_INFO {
            bthAddress: 0x1234,
            connectionType: kind,
            connected,
        };
        let handle = DBT_DEVTYP_HANDLE.0;
        let event = GUID_BLUETOOTH_HCI_EVENT;
        let one = message(handle, event, info(1, 1), 96);
        let read = told(DBT_CUSTOMEVENT, &one);
        assert_eq!(read, Some(BluetoothNotice::Connected(0x1234)));
        let one = message(handle, event, info(0, 3), 96);
        let read = told(DBT_CUSTOMEVENT, &one);
        assert_eq!(read, Some(BluetoothNotice::Disconnected(0x1234)));
        for quiet in [
            message(handle, event, info(1, 2), 96),
            message(handle, event, info(1, 1), 48),
            message(handle, GUID::zeroed(), info(1, 1), 96),
            message(3, event, info(1, 1), 96),
        ] {
            assert_eq!(told(DBT_CUSTOMEVENT, &quiet), None);
        }
        let read = told(DBT_DEVICEQUERYREMOVE, &one);
        assert_eq!(read, Some(BluetoothNotice::AdapterLeaves));
        // SAFETY: a null pointer is allowed.
        let read = unsafe { notice(WPARAM(DBT_CUSTOMEVENT as usize), LPARAM(0)) };
        assert_eq!(read, None);
    }
}
