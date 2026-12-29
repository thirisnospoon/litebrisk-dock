//! The battery and the Windows 11 power mode (ADR 0009).
//!
//! The modes are read and written with functions `powrprof.dll` exports without documenting
//! them. They are looked up at run time, and without them there are no modes. The calls ask
//! the power service; make them from a worker thread.

use std::marker::PhantomData;
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    E_NOTIMPL, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, GetSystemPowerStatus, HPOWERNOTIFY,
    PowerGetActiveScheme, PowerReadACValueIndex, RegisterPowerSettingNotification,
    SYSTEM_POWER_STATUS, SetThreadExecutionState, UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_CONSOLE_DISPLAY_STATE,
    GUID_POWER_SAVING_STATUS, GUID_POWERSCHEME_PERSONALITY, NO_SUBGROUP_GUID,
};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
use windows::core::{GUID, PCSTR, s, w};

use crate::error::Context;
use crate::window::WindowRef;
use crate::{Error, Result};

/// The battery as Windows reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    /// 0 to 100.
    pub percent: u8,
    pub plugged_in: bool,
    /// Battery saver is on.
    pub saver: bool,
    /// Windows' estimate of the time left, while on battery and once it has one.
    pub minutes_left: Option<u32>,
}

/// Keeps the PC and its screen on until dropped, on the thread that made it. Closing the lid and
/// the power button still put the PC to sleep.
#[derive(Debug)]
pub struct KeepAwake(PhantomData<*const ()>);

impl KeepAwake {
    pub fn new() -> Result<Self> {
        let state = ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED;
        // SAFETY: plain flags; 0 tells that they were refused.
        if unsafe { SetThreadExecutionState(state) }.0 == 0 {
            return Err(Error::last("keep the PC awake"));
        }
        Ok(Self(PhantomData))
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        // SAFETY: a plain flag, which takes back those set by `new`.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// `None` when the PC has no battery, or Windows does not know its charge now.
#[must_use]
pub fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid out pointer.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    from_status(&status)
}

fn from_status(status: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    let absent = status.BatteryFlag == UNKNOWN || status.BatteryFlag & NO_BATTERY != 0;
    if absent || status.BatteryLifePercent > 100 {
        return None;
    }
    let plugged_in = status.ACLineStatus == 1;
    Some(Battery {
        percent: status.BatteryLifePercent,
        plugged_in,
        saver: status.SystemStatusFlag == 1,
        minutes_left: (!plugged_in && status.BatteryLifeTime != u32::MAX)
            .then_some(status.BatteryLifeTime / 60),
    })
}

/// Has a window hear of a new charge, power source or battery saver state, and of the screen going
/// on or off, as
/// [`Event::PowerChanged`](crate::window::Event::PowerChanged). Stops when dropped.
#[derive(Debug)]
pub struct PowerWatch(Vec<HPOWERNOTIFY>);

impl PowerWatch {
    pub fn new(window: WindowRef) -> Result<Self> {
        let mut watch = Self(Vec::new());
        for setting in [
            GUID_BATTERY_PERCENTAGE_REMAINING,
            GUID_ACDC_POWER_SOURCE,
            GUID_POWER_SAVING_STATUS,
            GUID_CONSOLE_DISPLAY_STATE,
        ] {
            let recipient = HANDLE(window.hwnd().0);
            // SAFETY: a live window of this thread and a known setting; undone in `drop`.
            let registered = unsafe {
                RegisterPowerSettingNotification(recipient, &setting, DEVICE_NOTIFY_WINDOW_HANDLE)
            }
            .context("watch the battery")?;
            watch.0.push(registered);
        }
        Ok(watch)
    }
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        for &registered in &self.0 {
            // SAFETY: registered in `new` and undone once.
            let _ = unsafe { UnregisterPowerSettingNotification(registered) };
        }
    }
}

const EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);
/// Windows reports Balanced as no overlay at all, or as one of these.
const BALANCED: [GUID; 3] = [
    GUID::zeroed(),
    GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f),
    GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e),
];
/// The personality of a plan made from Balanced.
const PERSONALITY_BALANCED: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerMode {
    Efficiency,
    Balanced,
    Performance,
}

impl PowerMode {
    pub const ALL: [Self; 3] = [Self::Efficiency, Self::Balanced, Self::Performance];

    fn from_guid(guid: &GUID) -> Option<Self> {
        if *guid == EFFICIENCY {
            Some(Self::Efficiency)
        } else if *guid == PERFORMANCE {
            Some(Self::Performance)
        } else if BALANCED.contains(guid) {
            Some(Self::Balanced)
        } else {
            None
        }
    }

    fn guid(self) -> GUID {
        match self {
            Self::Efficiency => EFFICIENCY,
            // What Settings itself writes for Balanced.
            Self::Balanced => BALANCED[0],
            Self::Performance => PERFORMANCE,
        }
    }
}

/// Takes one GUID and returns a Win32 error code: the getters write it, the setters read it.
type GuidFn = unsafe extern "system" fn(*mut GUID) -> u32;

/// The functions for one power source.
#[derive(Clone, Copy)]
struct Source {
    get: GuidFn,
    set: GuidFn,
}

struct Functions {
    plugged_in: Source,
    on_battery: Source,
}

/// Looked up once; `None` where this Windows lacks any of them.
fn functions() -> Option<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| {
            // SAFETY: loads a system DLL from System32 only; it stays loaded for the life of the
            // process, which the pointers below rely on.
            let module =
                unsafe { LoadLibraryExW(w!("powrprof.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                    .ok()?;
            let find = |name: PCSTR| -> Option<GuidFn> {
                // SAFETY: a static, NUL-terminated name.
                let found = unsafe { GetProcAddress(module, name) }?;
                // SAFETY: each of these takes one GUID pointer and returns a Win32 error code;
                // the module is never unloaded.
                Some(unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, GuidFn>(found)
                })
            };
            Some(Functions {
                plugged_in: Source {
                    get: find(s!("PowerGetUserConfiguredACPowerMode"))?,
                    set: find(s!("PowerSetUserConfiguredACPowerMode"))?,
                },
                on_battery: Source {
                    get: find(s!("PowerGetUserConfiguredDCPowerMode"))?,
                    set: find(s!("PowerSetUserConfiguredDCPowerMode"))?,
                },
            })
        })
        .as_ref()
}

fn source(plugged_in: bool) -> Result<Source> {
    let functions =
        functions().ok_or_else(|| Error::from_code("find the power modes", E_NOTIMPL))?;
    Ok(if plugged_in {
        functions.plugged_in
    } else {
        functions.on_battery
    })
}

/// The mode Windows keeps for a power source. `None` when the active plan has no modes, or the
/// mode is one this does not know.
pub fn mode(plugged_in: bool) -> Result<Option<PowerMode>> {
    let source = source(plugged_in)?;
    if !plan_has_modes()? {
        return Ok(None);
    }
    let mut guid = GUID::zeroed();
    // SAFETY: `guid` is writable for the call.
    let status = unsafe { (source.get)(&mut guid) };
    check(WIN32_ERROR(status), "read the power mode")?;
    Ok(PowerMode::from_guid(&guid))
}

/// Sets the mode of a power source. Windows may keep another one: read it back.
pub fn set_mode(plugged_in: bool, mode: PowerMode) -> Result<()> {
    let mut guid = mode.guid();
    let source = source(plugged_in)?;
    // SAFETY: `guid` outlives the call, which only reads it.
    let status = unsafe { (source.set)(&mut guid) };
    check(WIN32_ERROR(status), "change the power mode")
}

/// Whether the active plan is Balanced or made from it: Windows has modes for no other.
fn plan_has_modes() -> Result<bool> {
    const READ: &str = "read the power plan";
    let mut scheme: *mut GUID = std::ptr::null_mut();
    // SAFETY: a valid out pointer; Windows allocates the GUID, freed below.
    check(unsafe { PowerGetActiveScheme(None, &mut scheme) }, READ)?;
    // SAFETY: on success `scheme` points to a GUID.
    let guid = unsafe { *scheme };
    // SAFETY: allocated by PowerGetActiveScheme with LocalAlloc and freed once.
    let _ = unsafe { LocalFree(Some(HLOCAL(scheme.cast()))) };
    let mut personality = 0;
    // SAFETY: the GUIDs outlive the call and `personality` is writable.
    let status = unsafe {
        PowerReadACValueIndex(
            None,
            Some(&guid),
            Some(&NO_SUBGROUP_GUID),
            Some(&GUID_POWERSCHEME_PERSONALITY),
            &mut personality,
        )
    };
    check(status, READ)?;
    Ok(personality == PERSONALITY_BALANCED)
}

fn check(status: WIN32_ERROR, action: &'static str) -> Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::from_code(action, status.to_hresult()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(flag: u8, percent: u8, line: u8, seconds: u32) -> SYSTEM_POWER_STATUS {
        SYSTEM_POWER_STATUS {
            ACLineStatus: line,
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            SystemStatusFlag: 0,
            BatteryLifeTime: seconds,
            BatteryFullLifeTime: u32::MAX,
        }
    }

    #[test]
    fn the_time_left_shows_only_on_battery_and_when_known() {
        let on_battery = from_status(&status(0, 45, 0, 7260)).unwrap();
        assert_eq!((on_battery.percent, on_battery.plugged_in), (45, false));
        assert_eq!(on_battery.minutes_left, Some(121));
        assert_eq!(
            from_status(&status(0, 45, 0, u32::MAX))
                .unwrap()
                .minutes_left,
            None
        );
        assert_eq!(
            from_status(&status(8, 45, 1, 7260)).unwrap().minutes_left,
            None
        );
    }

    #[test]
    fn a_pc_without_a_known_battery_has_none() {
        assert_eq!(from_status(&status(128, 255, 1, u32::MAX)), None);
        assert_eq!(from_status(&status(255, 50, 1, u32::MAX)), None);
        assert_eq!(from_status(&status(0, 255, 0, u32::MAX)), None);
    }

    #[test]
    fn modes_round_trip_their_ids() {
        for mode in PowerMode::ALL {
            assert_eq!(PowerMode::from_guid(&mode.guid()), Some(mode));
        }
        assert_eq!(
            PowerMode::from_guid(&BALANCED[2]),
            Some(PowerMode::Balanced)
        );
        assert_eq!(PowerMode::from_guid(&GUID::from_u128(1)), None);
    }

    /// Reads only: tests do not change the mode of the machine they run on.
    #[test]
    fn the_modes_can_be_read_where_windows_has_them() {
        if functions().is_some() {
            mode(true).unwrap();
            mode(false).unwrap();
        }
    }
}
