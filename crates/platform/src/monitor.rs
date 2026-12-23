//! Monitors, their layout and scale.

use windows::Win32::Foundation::{ERROR_NOT_FOUND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY,
};
use windows::core::{BOOL, PCWSTR};

use crate::error::Context;
use crate::{Error, RectPx, Result};

/// The most monitors read; far past any real desk.
const MAX_MONITORS: usize = 32;

/// A monitor as Windows lays it out on the virtual screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// Names the physical monitor on its port across restarts and reconnects: the monitor's
    /// device interface path, such as `\\?\DISPLAY#GSM5B09#5&1a2b3c&0&UID4352#{...}`. Falls back
    /// to the adapter output name (`\\.\DISPLAY1`), which can change when monitors are
    /// reconnected, when the path is not available.
    pub id: String,
    pub primary: bool,
    /// The whole monitor.
    pub bounds: RectPx,
    /// What is left to ordinary windows after the taskbar and appbars.
    pub work: RectPx,
    /// 96 at 100% scale.
    pub dpi: u32,
}

impl Monitor {
    /// Every monitor attached to the desktop, the primary one first. Never empty: no monitor
    /// at all is an error.
    pub fn all() -> Result<Vec<Self>> {
        let mut handles: Vec<HMONITOR> = Vec::new();
        // SAFETY: `collect` only runs during the call and receives a pointer to `handles`, which
        // outlives it.
        unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(collect),
                LPARAM((&raw mut handles) as isize),
            )
        }
        .ok()
        .context("list the monitors")?;
        if handles.is_empty() {
            return Err(Error::from_code(
                "list the monitors",
                ERROR_NOT_FOUND.to_hresult(),
            ));
        }
        let mut monitors = handles.into_iter().map(read).collect::<Result<Vec<_>>>()?;
        monitors.sort_by_key(|m| !m.primary);
        Ok(monitors)
    }

    /// The primary monitor: the one with the origin of the virtual screen.
    pub fn primary() -> Result<Self> {
        Self::all()?.into_iter().find(|m| m.primary).ok_or_else(|| {
            Error::from_code("find the primary monitor", ERROR_NOT_FOUND.to_hresult())
        })
    }

    /// Physical pixels per device-independent pixel.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
}

unsafe extern "system" fn collect(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    handles: LPARAM,
) -> BOOL {
    // SAFETY: `handles` is the pointer `Monitor::all` passed, valid for the whole enumeration,
    // and nothing else touches the vector meanwhile.
    let handles = unsafe { &mut *(handles.0 as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    BOOL::from(handles.len() < MAX_MONITORS)
}

fn read(monitor: HMONITOR) -> Result<Monitor> {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `info` is a MONITORINFOEXW whose size is set, which is how the call knows it may
    // write the device name.
    if !unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool() {
        return Err(Error::last("read the monitor's layout"));
    }
    let (mut dpi_x, mut dpi_y) = (0, 0);
    // SAFETY: both out pointers are valid.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .context("read the monitor's scale")?;
    let output = wide_to_string(&info.szDevice);
    Ok(Monitor {
        id: interface_path(&info.szDevice).unwrap_or(output),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        bounds: info.monitorInfo.rcMonitor.into(),
        work: info.monitorInfo.rcWork.into(),
        dpi: dpi_x,
    })
}

/// The device interface path of the first monitor on adapter output `device`.
fn interface_path(device: &[u16; 32]) -> Option<String> {
    let mut display = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: `device` is a NUL-terminated name from GetMonitorInfoW; `display` has its size set
    // and is a valid out pointer.
    unsafe {
        EnumDisplayDevicesW(
            PCWSTR(device.as_ptr()),
            0,
            &mut display,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    }
    .as_bool()
    .then(|| wide_to_string(&display.DeviceID))
    .filter(|path| !path.is_empty())
}

fn wide_to_string(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_has_one_primary_monitor_listed_first() {
        let monitors = Monitor::all().unwrap();
        assert!(!monitors.is_empty());
        assert!(monitors[0].primary);
        assert_eq!(monitors.iter().filter(|m| m.primary).count(), 1);
        assert!(monitors.iter().all(|m| !m.id.is_empty() && m.dpi >= 96));
    }
}
