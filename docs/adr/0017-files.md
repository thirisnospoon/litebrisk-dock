# 0017: Files dropped on an app, and recent files

Status: accepted

## Decision

**Dropped files.** The dock's window is a drop target. Files dragged over an app name it as the
pointer would, and dropping them opens them with that app:

- a program gets them through the shell's drop handler for its executable, as when files are
  dropped on it in Explorer;
- a Store app gets them through `IApplicationActivationManager::ActivateForFile`.

No command line is built. The launchpad, the recycle bin and File Explorer take no files, and the
pointer says so. A drop on the bin would delete without the question Explorer asks.

**Recent files.** The menu of an app shows up to six files opened last that Windows opens with
that app, the latest first; the menu of File Explorer shows folders. They come from the shortcuts
in the user's `Recent` folder, matched by the program of their kind of file
(`AssocQueryString`). The menu opens at once and the files are added above its rows when they
have been read.

Windows keeps that folder only while "Show recently opened items" is on in its settings. The dock
does not change that: with it off there are no recent files in the menu.

## Rejected

- The list each program gives the taskbar: `IApplicationDocumentLists` is documented for a
  program's own list. Asked for others it answered for 1 of 198 programs on the reference PC. The
  files behind the lists have no documented format. ADR 0020 reads those of the other kind, with
  the tasks a program gives itself; they are far simpler.
- Keeping our own record of what is opened: a history of the user's work that nobody asked for.

## Failure modes

- A program does not take files: it starts, or shows its own message.
- More than 256 files are dropped: all are refused.
- A file was opened with another program than its usual one: it shows under the usual one.
- The files are on a server: they are left out, since asking a server that is off about a file
  takes many seconds.

## Threat model

Paths come from the program the files are dragged from, or from shortcuts any program of the
user can write. They are bounded in number and length, given to the shell as items and never
parsed as commands. A recent file opens as from Explorer, on a click. Paths are not logged.
