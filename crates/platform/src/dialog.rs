//! Windows' task dialog: a heading, a text, buttons and at most one check box. The
//! executable's manifest must ask for version 6 of the common controls.

use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_SIZE_TO_CONTENT, TDF_VERIFICATION_FLAG_CHECKED, TaskDialogIndirect,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

use crate::Result;
use crate::error::Context;

/// The first id given to a button; the ones below belong to Windows' own (2 is Cancel).
const FIRST_BUTTON: i32 = 100;
/// The id of the program's icon in its resources.
const ICON: u16 = 1;

/// What the dialog shows. The program's own icon is next to the heading.
#[derive(Debug, Clone, Copy)]
pub struct Dialog<'a> {
    pub title: &'a str,
    pub heading: &'a str,
    pub text: &'a str,
    /// Left to right; the first is chosen with Enter.
    pub buttons: &'a [&'a str],
    /// A check box and whether it starts checked.
    pub check: Option<(&'a str, bool)>,
}

/// How the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// The index of the button; `None` when the dialog was closed with Esc or its cross.
    pub button: Option<usize>,
    pub checked: bool,
}

/// Shows `dialog` and waits for the answer.
pub fn ask(dialog: &Dialog<'_>) -> Result<Answer> {
    // SAFETY: a null module name returns this executable's module; nothing is freed.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.context("find the module")?;
    let title = HSTRING::from(dialog.title);
    let heading = HSTRING::from(dialog.heading);
    let text = HSTRING::from(dialog.text);
    let labels: Vec<HSTRING> = dialog.buttons.iter().map(|&b| HSTRING::from(b)).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = labels
        .iter()
        .zip(FIRST_BUTTON..)
        .map(|(label, id)| TASKDIALOG_BUTTON {
            nButtonID: id,
            pszButtonText: PCWSTR(label.as_ptr()),
        })
        .collect();
    let check = dialog.check.map(|(label, _)| HSTRING::from(label));
    let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT;
    if dialog.check.is_some_and(|(_, checked)| checked) {
        flags |= TDF_VERIFICATION_FLAG_CHECKED;
    }
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: module.into(),
        dwFlags: flags,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        // An integer resource id passed as a pointer, as the API defines.
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: PCWSTR(std::ptr::without_provenance(usize::from(ICON))),
        },
        pszMainInstruction: PCWSTR(heading.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: FIRST_BUTTON,
        pszVerificationText: check
            .as_ref()
            .map_or(PCWSTR::null(), |check| PCWSTR(check.as_ptr())),
        ..Default::default()
    };
    let mut pressed = 0;
    let mut checked = BOOL::default();
    // SAFETY: the strings and buttons `config` points to outlive the call; both out pointers
    // are valid.
    unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut checked)) }
        .context("show the dialog")?;
    Ok(Answer {
        button: usize::try_from(pressed - FIRST_BUTTON)
            .ok()
            .filter(|&index| index < buttons.len()),
        checked: checked.as_bool(),
    })
}
