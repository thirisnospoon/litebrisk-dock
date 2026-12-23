# 0008. The installer

Accepted, 2026-12-23.

## Decision

A release has two files: `litebrisk-dock-<version>-setup.exe` and a zip with the same
program for running without installing. `cargo xtask dist` makes both.

The setup is a crate of this workspace (`crates/setup`). It installs for the current user,
with no administrator rights:

- One dialog: what the dock does to the taskbar, the folder, the size, a check box Start
  when I sign in, and Install. Then the dock starts; there is no last page.
- Files go to `%LOCALAPPDATA%\Programs\Litebrisk Dock`, a shortcut to the Start menu, and an
  entry to Windows' list of installed apps, under `HKEY_CURRENT_USER`. That entry is the
  only record of the install.
- The check box is the switch from Dock settings (ADR 0004). It starts out unchecked on a
  first install and as the switch is on an update.
- Over an existing install it updates that one, wherever it is. A running dock is asked to
  exit, started again after, and keeps its settings.
- Uninstall asks once. It has the dock exit, gives back a taskbar a crashed dock left hidden,
  deletes the sign-in task if it starts this install, the shortcut, the files and the entry.
  The data folder stays and the dialog says where it is; a check box, off by default, deletes
  the files the dock made there.
- `--silent` does either without a dialog: an install leaves the sign-in switch as it is and
  starts the dock only if one was running; an uninstall keeps the settings.

The dialogs are Windows' task dialogs. They follow the user's text size, contrast and screen
reader, and cost no code of ours.

The setup carries the files at its end as a list of name, size and bytes, then the length and
a marker. The same program without that tail is copied to the install folder as
`uninstall.exe`. Windows does not delete a program that runs, so the uninstaller continues in a
copy in the temporary folder, which the next setup or uninstall deletes.

### Stopping a dock that runs

The setup posts `WM_CLOSE` to the dock's window, which is Exit, once a second until it can
take the lock that lets one dock run per session, for 15 seconds at most. It then holds the
lock until the files are in place, so no dock starts from half of them. It never ends a
process: a dock that was killed leaves the taskbar hidden.

## Alternatives rejected

- **Inno Setup or NSIS.** A download and a second language in the build, and code of ours
  would still be needed to stop the dock and restore the taskbar in the right order.
- **MSI.** Its per-user mode is awkward, and closing the dock and restoring the taskbar
  would be custom actions, the part of MSI that fails most.
- **MSIX.** Cannot be installed without a certificate, and virtualizes the registry and
  AppData.
- **A window drawn like the dock.** Buttons, focus, keyboard and screen reader support for
  two dialogs seen once.
- **No installer.** The sign-in task names the executable's path, and a program run from
  Downloads is moved or deleted sooner or later.

## Failure modes

- A file cannot be written: new files are written next to the old ones and swapped in only
  when all are there; a failed swap puts back what was swapped. The dialog names the file
  and offers Try again.
- The dock does not exit in 15 seconds: nothing has been changed; the dialog says to exit it.
- The shortcut or the sign-in task fails: the files are in place and the dialog says what
  failed; Try again repeats every step.
- The uninstall stops half way: the entry in the list of installed apps is deleted last, so
  it can be started again from there.
- An old file is still open after an update: it stays as `<name>.old` until the next one.
- Another user on the machine, or the same user in another session, runs a dock from their
  own install: not affected; both the lock and the window are the session's.

## Threat model

The setup runs with the user's rights and writes under the user's profile and
`HKEY_CURRENT_USER`. Its manifest says `asInvoker`; without that Windows takes a program
named "setup" for one that needs elevation.

The tail is read with limits (16 files, 64 MB, plain file names) and only the names the
setup knows are written, so a damaged file cannot write outside the install folder. The tail
is not signed on its own: whoever can change the file can change the program in front of it.
`SHA256SUMS` and, once there is a certificate, the code signature cover both.

## The code signature

Not there yet. SignPath Foundation signs open-source projects for free: it holds the key and the
certificate is in its name. It signs what a build service made from the public repository, so the
release has to be built in CI, and the project has to be accepted first. A certificate of our own
costs from about 70 euros a year, and since March 2026 none is valid for longer than 458 days.
Microsoft's signing service takes individuals from the USA and Canada only.

The order at a release: the programs inside, then the setup, then the `.sig` of ADR 0014, which
is made from the signed setup.

Until then SmartScreen warns about an unknown publisher; the release notes say so and how to
check the sum.
