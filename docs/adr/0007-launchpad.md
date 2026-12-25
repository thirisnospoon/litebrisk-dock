# 0007: The launchpad

Status: accepted

## Context

The dock holds the programs used every day. The rest are in the Start menu, whose list cannot
be arranged. The launchpad shows all of them on the whole screen, in an order the user makes,
and finds one by typing.

## Decision

The first item of the dock opens a window that covers the dock's monitor, right behind the
dock, which stays in reach; the same item closes it. It lives in the dock process and
only while it is open: opening creates the window and its composition tree, closing destroys
both and frees the icons but those of the first page, about a megabyte. While closed it makes
no wakeups.

- **Programs** come from the shell's app list (`shell:AppsFolder`), the list behind the Start
  menu: desktop and Store programs alike. A shell thread reads it on each opening; the window
  shows the last known programs at once and corrects them when the list arrives. The list
  also holds documents, web pages, folders and uninstallers; an entry is a program when it
  has no target (Store programs), names a part of Windows or a game store's address, or its
  target is a file that runs and is not an uninstaller. Of two entries with the same name and
  target one is shown.
- **Tools**: the list mixes the programs people open with parts of Windows, developer
  consoles and second shortcuts to the same program. New ones of these go into one folder,
  "Tools", at the end of the grid, so nothing is hidden and search finds them. An entry is a
  tool when its target is in the Windows folder or a Windows SDK, is a script or a console
  file, or does not exist; when it is a package of Windows itself other than Settings; when
  its English name ends in a word such as "settings", "installer" or "command prompt"; or when
  another entry opens the same program and is the main one, by its id or by having the name of
  their folder in the Start menu.
- **Products**: two or more programs left in the same folder of the Start menu share a folder
  here, by that name: "Git", "Python 3.14". Web apps, which all open the browser, games of a
  store, and folders for programs of any kind, such as Accessories, are left out of this.
- All these rules only place what is new. What the user moved stays where it is, a folder can
  be renamed, and a right click on a program moves it to Tools or out of it.
- **Hidden programs**: the same menu hides a program. It leaves the grid and its folder, keeps
  its place in both, and is still found by the search, where the menu has "Unhide". Only the
  user hides; nothing is hidden by a rule.
- **Pages** can have free room at the end. The first drag makes the pages the user sees fixed:
  from then on a tile that leaves a page leaves room on it, and nothing comes from the next
  page to fill it. Into a full page a tile pushes the last one to the beginning of the next.
  While a tile is dragged there is an empty page at the end, which stays if the tile is dropped
  there; a page left empty goes. On a screen that shows fewer tiles the rest of a page moves
  on, without changing what is stored until something is dragged there.
- **Icons** are loaded by a helper process, the visible page first, then the pages beside it.
  The helper is the same executable with `--icons`, started when an icon is missing from the
  cache or old, and ended with the window. The shell keeps about 33 MB of its own in a process
  that asked it for 170 icons and has no call to give them back; the dock would go over its
  budget for good. The helper has four threads: the shell takes tens of milliseconds for an
  icon it has not shown lately, and works on several at once. 137 icons took 8.7 s on one
  thread and 1.9 s on four. Tiles further away are not
  kept, and past 400 icons those are dropped too, so memory does not grow with the number of
  programs. A shortcut whose icon file is missing gets the icon of the program it opens.
- **Cache**: `launchpad.cache` in the data folder has the programs and icons last seen, at most
  48 MB, about 4 MB for 140 programs. It is read when the launchpad opens and written when it
  closes with something new. An icon older than a day is shown and then asked for again. When
  there is no cache yet, the dock makes it once, two seconds after its start, with a helper of
  the lowest priority that ends after a minute at most, so the first opening has its icons too.
- **Backdrop**: a 256 pixel thumbnail of the wallpaper, blurred and darkened once on the
  shell thread and stretched by the compositor. It hides the windows behind, so names read
  over anything, and costs a quarter of a megabyte.
- **Order and folders** are the launchpad's own, in `launchpad.json` in the data folder: a
  list of programs, by their app list id, and folders with a name and programs, the places in
  the list where a page begins, and the hidden programs. The last two are fields of their own,
  so version 0.1.0 reads the file and ignores them. The dock's
  pins and the Start menu are neither read for it nor changed. A program not in the file goes
  to the end. One in the file but not installed is not shown and keeps its place, since Store
  programs disappear from the list while they update. The file is written with the same
  atomic write as the settings, when a drag or a rename ends.
- **Folders**: dropping an icon on another makes one, dragging the last but one program out
  removes it. An icon pulled out of an open folder closes it and is dropped on the grid. Esc
  during a drag puts everything back.
- **Search** starts with the first typed letter and matches the beginnings of the words of a
  name. It runs on the names in memory; nothing is indexed and nothing leaves the machine.
- **Motion** uses the dock's springs and compositor: the grid fades and scales in as one layer,
  pages follow the pointer or the wheel as one layer each. Time comes from the compositor's
  estimate of the next frame, not from when the thread woke, which varies within a frame and
  showed as jitter. The estimate sometimes stands still for a frame and then jumps by two, so a
  step is never shorter than one refresh. While something moves, a frame spends at most 2 ms on
  drawing tiles and taking in icons; the rest waits until the motion ends.
- **Launching** goes through the same path as a pinned item (`ShellExecuteExW` on
  `shell:AppsFolder\<id>`).

- **Corner**: three round buttons at the bottom right. The user's picture opens a menu with the
  name, Account settings, Lock and Sign out; the gear opens Windows' settings; the power button
  opens a menu with Sleep, Hibernate where the PC can, Restart and Shut down. Programs with
  unsaved work can stop signing out, restarting and shutting down, as from the Start menu. The
  picture is the file Windows itself shows on the sign-in screen, read when the launchpad opens;
  without one there is a letter.

The search also finds files and settings and works out sums (ADR 0015).

Esc, a click between icons, and turning to another window close it.

## Rejected

- A process of its own: another start to wait for on each opening, and another 15 MB.
- A window kept hidden: opens a little sooner, holds its bitmaps all day.
- Reading the Start menu's folders of shortcuts: misses Store programs and shows
  uninstallers and web links beside each program.
- Telling tools by how often a program is started: the counts Windows keeps (`UserAssist`)
  are undocumented and incomplete. On the reference PC they ended ten months back and had
  nothing on programs used every day.
- Hiding what looks like a tool: a wrong guess would make a program impossible to find.
- Keeping the order in `settings.json`: a file the user edits by hand should not hold
  hundreds of generated lines.

## Failure modes

- `launchpad.json` is damaged: it is set aside under another name, the log says so, and the
  programs show in alphabetical order.
- The icon helper ends early, as when another program's icon handler faults: what it was asked
  shows without an icon until the next opening, and a new helper loads the rest. One that
  cannot be started leaves placeholders; names, search and launching work.
- `launchpad.cache` is damaged or from another version: it is ignored and written again.
- The app list cannot be read: the window says so, and Esc closes it.
- A program is uninstalled while the window is open: launching it fails and is logged.
- `launchpad.json` is there and cannot be read (another program holds it): the order is not
  written until the dock starts again, so what the user made is not replaced.
- The device is lost: the window closes, and the next opening starts anew.

## Threat model

The names and icons are any installed program's to choose, and an icon may come from a
handler another program installed, which runs in the helper and not in the dock. The helper
is this executable with one fixed argument, in a job object that ends it with the dock, and
inherits its two pipes and no other handle. It has the user's rights, so it contains faults,
not attacks. The dock checks its answers like a file: lengths are bounded, and an answer to
nothing asked ends it.

Names are shown as text only and cut to the width of a cell; the number of programs, folders and
the length of names read from the files are bounded, as are the sizes of cached icons. An id is
launched only as an item of the shell's app list, which refuses anything that is not in it, a
path to another program included, so a changed file cannot name a command. What is typed into
the search is not stored or logged.

## To measure in the first slice

Time from click to first frame, frames missed while opening and paging with 150 programs,
memory while open, and that memory returns to the dock's own after closing.
