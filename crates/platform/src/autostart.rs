//! Starting a program when the user signs in, with a Task Scheduler task (ADR 0004).
//!
//! The calls wait on the Task Scheduler service; call them from a worker thread that has
//! entered an [`Apartment`](crate::shell::Apartment).

use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{
    IExecAction, ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
    TaskScheduler,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface, PWSTR};

use crate::error::Context;
use crate::handle::OwnedHandle;
use crate::{Error, Result};

/// Whether the task `name` exists, is enabled and starts `exe`.
pub fn is_on(name: &str, exe: &Path) -> Result<bool> {
    let exe = text_of(exe)?;
    Ok(target(&root()?, &task_name(name, &user_sid()?))?
        .is_some_and(|target| target.eq_ignore_ascii_case(exe)))
}

/// Registers the task `name` to start `exe`, without arguments, whenever this user signs in.
/// Replaces a task of that name.
pub fn turn_on(name: &str, exe: &Path) -> Result<()> {
    let sid = user_sid()?;
    let xml = definition(name, &sid, text_of(exe)?);
    register(&root()?, &task_name(name, &sid), &xml)
}

/// Deletes the task `name`. One that does not exist is no error.
pub fn turn_off(name: &str) -> Result<()> {
    delete(&root()?, &task_name(name, &user_sid()?))
}

/// The root folder is shared by the users of the machine, so the name says whose task it is.
fn task_name(name: &str, sid: &str) -> BSTR {
    BSTR::from(format!("{name} {sid}"))
}

fn root() -> Result<ITaskFolder> {
    let nothing = VARIANT::default();
    // SAFETY: plain in-process activation; the caller entered an apartment.
    let service: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
            .context("start Task Scheduler's client")?;
    // SAFETY: empty variants mean this computer and the current user.
    unsafe { service.Connect(&nothing, &nothing, &nothing, &nothing) }
        .context("connect to Task Scheduler")?;
    // SAFETY: the service is connected; the string outlives the call.
    unsafe { service.GetFolder(&BSTR::from("\\")) }.context("open the task folder")
}

/// What the task runs; `None` when it is missing, disabled or runs no program.
fn target(folder: &ITaskFolder, name: &BSTR) -> Result<Option<String>> {
    const READ: &str = "read the sign-in task";
    // SAFETY: a query by name on a valid folder.
    let task = match unsafe { folder.GetTask(name) } {
        Ok(task) => task,
        Err(error) if is_missing(&error) => return Ok(None),
        Err(error) => return Err(Error::new(READ, &error)),
    };
    // SAFETY: a query on a valid task.
    if !unsafe { task.Enabled() }.context(READ)?.as_bool() {
        return Ok(None);
    }
    // SAFETY: as above.
    let definition = unsafe { task.Definition() }.context(READ)?;
    // SAFETY: a query on a valid definition.
    let actions = unsafe { definition.Actions() }.context(READ)?;
    // SAFETY: a query on a valid collection, which counts from 1. A registered task has at
    // least one action, and an index past the end is an error, not undefined.
    let action = unsafe { actions.get_Item(1) }.context(READ)?;
    let Ok(program) = action.cast::<IExecAction>() else {
        return Ok(None);
    };
    let mut path = BSTR::new();
    // SAFETY: `path` is a valid out pointer to an empty string, which the call replaces.
    unsafe { program.Path(&mut path) }.context(READ)?;
    Ok(Some(String::from_utf16_lossy(&path)))
}

fn register(folder: &ITaskFolder, name: &BSTR, xml: &str) -> Result<()> {
    let nothing = VARIANT::default();
    // SAFETY: every argument outlives the call. The user is the one named in the XML, whose
    // token is used when they sign in, so no password is passed.
    unsafe {
        folder.RegisterTask(
            name,
            &BSTR::from(xml),
            TASK_CREATE_OR_UPDATE.0,
            &nothing,
            &nothing,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &nothing,
        )
    }
    .context("register the sign-in task")?;
    Ok(())
}

fn delete(folder: &ITaskFolder, name: &BSTR) -> Result<()> {
    // SAFETY: a call by name on a valid folder; the flags are reserved.
    match unsafe { folder.DeleteTask(name, 0) } {
        Err(error) if !is_missing(&error) => Err(Error::new("delete the sign-in task", &error)),
        _ => Ok(()),
    }
}

fn is_missing(error: &windows::core::Error) -> bool {
    error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
}

/// The task as Task Scheduler's XML. The settings that differ from its defaults: it runs on
/// battery and without a time limit, and at normal priority, which the programs it starts
/// inherit (the default, 7, is below normal).
fn definition(name: &str, sid: &str, exe: &str) -> String {
    let (name, exe) = (escape(name), escape(exe));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts {name} when you sign in. Turn it on or off in the settings of {name}.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <UserId>{sid}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="User">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="User">
    <Exec>
      <Command>{exe}</Command>
    </Exec>
  </Actions>
</Task>"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn text_of(exe: &Path) -> Result<&str> {
    // A path that is not valid Unicode cannot be written in the task's XML.
    exe.to_str().ok_or_else(|| {
        Error::from_code(
            "name the program to start",
            windows::Win32::Foundation::E_INVALIDARG,
        )
    })
}

/// The current user's security identifier in its text form.
pub(crate) fn user_sid() -> Result<String> {
    const READ: &str = "read the user's identifier";
    /// The structure and the longest SID (68 bytes) after it, aligned for the pointer in it.
    #[repr(C, align(8))]
    struct Buffer([u8; 128]);

    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of this process needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: `token` is a valid out pointer.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.context(READ)?;
    // SAFETY: the call above returned a handle that nothing else closes.
    let token = unsafe { OwnedHandle::new(token) };
    let mut buffer = Buffer([0; 128]);
    let mut length = 0;
    // SAFETY: the buffer is writable for the length given and outlives the call.
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            Some((&raw mut buffer).cast()),
            size_of::<Buffer>() as u32,
            &mut length,
        )
    }
    .context(READ)?;
    // SAFETY: on success the buffer starts with a TOKEN_USER, and it is aligned for one.
    let user = unsafe { &*(&raw const buffer).cast::<TOKEN_USER>() };
    let mut text = PWSTR::null();
    // SAFETY: the SID points into `buffer`, which is alive; `text` is a valid out pointer.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }.context(READ)?;
    // SAFETY: the call returned a valid NUL-terminated string.
    let sid = unsafe { text.to_string() };
    // SAFETY: the string was allocated with LocalAlloc, as ConvertSidToStringSidW says, and is
    // freed once.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    sid.map_err(|_| Error::from_code(READ, windows::Win32::Foundation::E_UNEXPECTED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Apartment;

    #[test]
    fn the_user_has_an_identifier() {
        assert!(user_sid().unwrap().starts_with("S-1-"));
    }

    #[test]
    fn a_path_cannot_break_out_of_the_definition() {
        let xml = definition("Test", "S-1-5-18", r"C:\a & b\</Command><x>.exe");
        assert!(xml.contains(r"<Command>C:\a &amp; b\&lt;/Command&gt;&lt;x&gt;.exe</Command>"));
    }

    /// Registers a real task, disabled so that a test stopped half way leaves nothing that
    /// runs, and deletes it.
    #[test]
    fn a_task_is_registered_read_and_deleted() {
        let _com = Apartment::enter().unwrap();
        let folder = root().unwrap();
        let sid = user_sid().unwrap();
        let name = task_name(&format!("Autostart test {}", std::process::id()), &sid);
        assert_eq!(target(&folder, &name).unwrap(), None);

        let exe = r"C:\no such folder & more\none.exe";
        let xml = definition("a test", &sid, exe);
        let disabled = xml.replace("<Settings>", "<Settings><Enabled>false</Enabled>");
        register(&folder, &name, &disabled).unwrap();
        let while_disabled = target(&folder, &name);
        // SAFETY: a query by name on a valid folder.
        let task = unsafe { folder.GetTask(&name) };
        // SAFETY: a query on a valid task.
        let stored = task.and_then(|task| unsafe { task.Xml() });
        delete(&folder, &name).unwrap();

        assert_eq!(while_disabled.unwrap(), None);
        let stored = String::from_utf16_lossy(&stored.unwrap());
        assert!(stored.contains("no such folder &amp; more"));
        assert!(stored.contains("<Priority>5</Priority>"));
        assert!(stored.contains("LogonTrigger"));
        assert_eq!(target(&folder, &name).unwrap(), None);
        delete(&folder, &name).unwrap();
    }
}
