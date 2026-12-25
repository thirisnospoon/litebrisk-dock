# 0020: What an app offers in its menu

Status: accepted

## Context

A right click on a taskbar button shows what the program itself offers there: a private window, a
new chat, the pages visited most. Programs hand these jump lists to Windows with
`ICustomDestinationList`, and nothing gives them to another program. The dock's menu had none of
them, and its last row, "Exit", ended the dock while it read as the app's.

## Decision

The menu of an app shows its jump list above the dock's own rows: the lists under their titles,
the recent files of ADR 0017, then the tasks. The menu opens at once and they are added when they
have been read.

Windows keeps a jump list in a file under `Recent\CustomDestinations`, named after a CRC-64 of
the AppUserModelID. The layout is not documented, but Windows has kept it since Windows 7. The
dock reads it with a size limit and as far as it makes sense; the entries are shortcuts, which
Windows' own `ShellLink` loads. A program that names no AppUserModelID is looked up in the list of
installed programs by its path.

A click loads the shortcut again and invokes its default command, as Explorer does. No command
line is built.

At most 6 entries of a list and 12 tasks show. When the menu would be higher than the monitor the
lists give way. An entry with the label of a row of the dock is left out.

An app's menu says nothing about the dock. "Exit Litebrisk Dock" is in the menu of the launchpad's
icon, of the bar beside the icons and of the corner by the clock.

### Windows' own places

The menu under the launchpad's icon has what a right click on the Start button gives: Run, Terminal,
Task Manager, Settings, Control Panel, Device Manager, Disk Management and a few more. The menu of
File Explorer has the user's folders and the drives in the PC or plugged into it; network drives are
left out, since they can keep the menu waiting. The list is fixed in the code (`dock::menu`). Each
entry is a shell name, an `ms-settings:` address or a file in the folder `GetSystemDirectoryW` gives,
opened with `ShellExecuteExW` like a pinned item, never a command line. Windows asks before it opens
the Terminal as administrator.

## Rejected

- `IApplicationDocumentLists`: see ADR 0017. It never gives the tasks.
- The COM class Explorer reads the lists with: not documented either, and its interface has
  changed between versions of Windows, which would crash the dock rather than show nothing.
- Actions the user writes: a setting to fill in by hand, for what most programs already offer.

## Failure modes

- Windows changes the layout: another version number, or entries that do not load, give no
  actions. The rest of the menu stays.
- A list holds files instead of shortcuts: it is shown up to the first of them.
- The program was removed: Windows says that the shortcut leads nowhere.
- The user turned recently opened items off: programs can give no lists then, only tasks.

## Threat model

Any program of the user can write these files, as it can the taskbar's. Their size and the number
of entries are bounded, the reader checks every length, and a shortcut is loaded by the class
Explorer uses. Nothing runs without a click on its row. Titles are cut and stripped of control
characters; neither they nor paths are logged.
