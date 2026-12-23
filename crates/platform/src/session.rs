//! Locking and ending the user's session, and turning the PC off.

use windows::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID, WIN32_ERROR};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, ExitWindowsEx, InitiateShutdownW, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
    SHUTDOWN_FLAGS, SHUTDOWN_HYBRID, SHUTDOWN_POWEROFF, SHUTDOWN_RESTART,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::Result;
use crate::error::Context;
use crate::handle::OwnedHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// Does what the Start menu's button of the same name does. Programs with unsaved work are
/// asked first, and may stop it.
pub fn end(how: End) -> Result<()> {
    match how {
        // SAFETY: no arguments.
        End::Lock => unsafe { LockWorkStation() }.context("lock the PC"),
        End::Sleep => {
            allow().context("put the PC to sleep")?;
            // SAFETY: plain values: sleep, not hibernate, and let programs and timers wake it.
            let slept = unsafe { SetSuspendState(0, 0, 0) };
            if slept != 0 {
                Ok(())
            } else {
                Err(crate::Error::last("put the PC to sleep"))
            }
        }
        End::SignOut => {
            // SAFETY: plain values; nothing is forced to close.
            unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) }.context("sign out")
        }
        End::Restart => shut_down(SHUTDOWN_RESTART).context("restart the PC"),
        // Hybrid is what the Start menu does: the next start is faster when that is turned on.
        End::ShutDown => shut_down(SHUTDOWN_POWEROFF | SHUTDOWN_HYBRID).context("shut the PC down"),
    }
}

fn shut_down(flags: SHUTDOWN_FLAGS) -> windows::core::Result<()> {
    allow()?;
    // SAFETY: this PC, no message, now, and nothing is forced to close.
    let status = unsafe { InitiateShutdownW(None, None, 0, flags, SHTDN_REASON_FLAG_PLANNED) };
    WIN32_ERROR(status).ok()
}

/// Turns on the right to shut the PC down, which every user has but no program starts with.
fn allow() -> windows::core::Result<()> {
    let mut token = HANDLE::default();
    // SAFETY: no arguments; the handle it gives needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: this process's own handle, and a valid out pointer.
    unsafe { OpenProcessToken(process, TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) }?;
    // SAFETY: the call above opened it for this function alone.
    let token = unsafe { OwnedHandle::new(token) };
    let mut id = LUID::default();
    // SAFETY: a constant name and a valid out pointer.
    unsafe { LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id) }?;
    let wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: id,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: a live token and one initialized privilege; the state before is not asked for.
    unsafe { AdjustTokenPrivileges(token.raw(), false, Some(&wanted), 0, None, None) }?;
    // It also succeeds when the user may not shut the PC down.
    // SAFETY: a plain query right after the call.
    let left_out = unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED;
    if left_out {
        return Err(ERROR_NOT_ALL_ASSIGNED.into());
    }
    Ok(())
}
