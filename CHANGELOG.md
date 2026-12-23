# Changelog

All notable changes are listed here. The project follows
[Semantic Versioning](https://semver.org/).

## Unreleased

## 0.1.0 - 2026-12-23

The first release.

- A dock at the bottom of the screen shows the pinned apps on a translucent background.
  Icons grow under the pointer and settle back when it leaves. Click launches an app;
  Exit in the right-click menu closes the dock.
- The first start imports the apps pinned to the taskbar into `settings.json`.
- Open apps are shown: a dot under pinned apps that are running, and an icon at the end
  for each open app that is not pinned. Click brings an app's window to the front, minimizes
  it when it is already there, and steps through an app's windows. Right click keeps an
  open app in the dock or removes a pinned one.
- Drag an icon along the dock to change its place; the others make room. Drag a pinned app
  up off the dock, until Remove shows above it, to remove it. A right click while dragging
  puts the icon back.
- A notification area at the right end of the screen, in the dock's style: other
  programs' tray icons (click, double click and right click work as on the taskbar), a
  button for quick settings, and the clock with the date, which opens notifications and
  the calendar. Icons keep their place when a program adds them again.
- Tray icons start hidden under an arrow, as on the taskbar. Drag an icon next to the
  clock to keep it shown, between shown icons to reorder them, or onto the arrow to hide
  it; the choice is kept in `settings.json`.
- The clock shows the time in semibold and the day under it, shorter and dimmer
  ("Mon 21 Dec"). A second click on the clock or the quick settings button closes the
  panel it opened, and quick settings close with Esc or a click elsewhere, as on the
  taskbar.
- The keyboard layout next to quick settings ("EN", "RU"). Click switches the window in
  front to the next layout; right click lists the layouts and opens the language settings.
  It follows every way to switch, whatever the keys.
- The network and the sound next to the clock, in place of the plain quick settings button.
  The wheel over them changes the volume; right click shows the network's name and the
  volume, mutes, and opens the sound and network settings.
- The battery, filled as far as its charge with the number inside: green with a bolt while
  plugged in, yellow with a leaf in battery saver, red from 20% down. Click it for
  the time left and the power modes (Best power efficiency, Balanced, Best performance) of
  the power source in use.
- An app's windows, with live pictures, when the pointer rests on its icon. Click one to go to
  it, or close it there. The right-click menu lists them by title and closes one or all.
- An app that wants attention hops once, and an orange bar replaces its dot until you go to it.
- Labels: an app's name over its icon, and over the notification area what each part is, after
  a moment.
- Right-click menus are drawn in the dock's style. Arrows, Enter and Esc work in them.
- Dock settings, under the hidden icons: icon size, magnification on or off, how large the
  icon under the pointer grows, and the space below the dock. The dock follows a slider
  while it is dragged; letting go saves the change.
- Start at sign-in, in Dock settings, off until you turn it on. The dock then starts with
  the session, ahead of the programs Windows starts itself, and the taskbar stays hidden
  between sessions so it does not flash.
- A setup for the current user, without administrator rights: it installs the dock, updates
  it in place while it runs, and removes it from Installed apps. `--silent` does it without
  a dialog. A zip with the same files is next to it.
- A launchpad: the first icon of the dock shows every installed program on the whole
  screen, over a blurred copy of the wallpaper. Type to search, turn pages with the wheel,
  a drag or Page Up and Page Down. Drag an icon to arrange them, onto another to make a
  folder, out of a folder to take it back; click a folder's name to change it. The order is
  the launchpad's own, in `launchpad.json`. Several programs of one product start in a folder
  together; parts of Windows, developer consoles, settings and installers of other programs
  start in a folder named Tools at the end. Right click a program to move it to Tools or out
  of it. Icons are kept in `launchpad.cache`, so they show as soon as the launchpad opens.
- While the dock runs, the taskbar is hidden and maximized windows end above the dock.
  Exit, the end of the session (unless the dock starts at sign-in), and a dock that keeps
  crashing all give the taskbar back with its auto-hide setting as it was.
  `litebrisk-dock.exe --restore-taskbar` does the same by hand.
- A crashed dock is started again, after 0, 0.5 and 2 seconds.
- `settings.json` sets the icon size (32 to 96), whether icons grow under the pointer,
  which monitor the dock is on, and both options for each monitor separately.
- Problems are logged to `logs\dock.log` and `logs\supervisor.log` in the data folder,
  each capped at 2 MB with its rotated copy.
