# Changelog

All notable changes are listed here. The project follows
[Semantic Versioning](https://semver.org/).

## Unreleased

## 0.4.1 - 2026-12-29

- Alt+Shift shows the dock's language panel too: hold Alt and tap Shift to go on to the next language.
  Ctrl+Shift does when it is the one chosen in Windows. The setting is now "Language panel when
  switching".
- The language panel goes away sooner.
- A right click on a hidden tray icon keeps the hidden icons open while its menu is.
- The label of a hidden tray icon shows above all of them and no longer covers the row above it.
- The weather is in Celsius or Fahrenheit by the country set in Windows. It went by the format of dates
  and numbers, so the American format showed Fahrenheit anywhere.
- The living wallpaper stayed the same for an hour when the PC went to sleep while pictures were being
  drawn. The right picture now comes shortly after the PC wakes and after a film or a game has ended.
- The living wallpaper no longer falls behind while the processors are busy.

## 0.4.0 - 2026-12-26

- While you drag a file, text or a picture, rest on an app in the dock: its window comes forward, so
  you can drop into a chat or a folder there. With several windows, rest on the picture of one. An
  app that is not running starts.
- The settings of the calendar open those of Google Calendar and Outlook, and say step by step what
  to copy there.
- Switching windows is smooth: the one you choose in the dock or with the dock's Alt+Tab fades in
  over the others. "Smooth window switching" in Dock settings turns it off.
- Space on a file selected in File Explorer or on the desktop shows it at once: pictures, PDF, films,
  sounds and text. The arrows go on to the next file. "Space shows the selected file" in Dock settings
  turns it on; it is off by default.
- Turn the wheel over an app's icon to change the volume of that app alone.
- "Processor and memory" in Dock settings puts two small bars next to the clock. Click them to see
  which programs keep the PC busy. It is off by default.
- "Remember window places" in Dock settings sends windows back to where they were when a monitor is
  connected again. It is off by default.
- "Notifications" in the calendar opens a list of the dock's own, sorted by program, to open or clear.
- "Notification cards" in Dock settings shows new notifications as cards in the dock's style. Those with
  buttons or a picture show as Windows shows them. It is off by default.
- Windows grow and shrink smoothly again when you maximize or restore them with the mouse, or drag them
  to an edge.
- "Living wallpaper" in Dock settings paints the desktop on your PC: mountains, a volcano, a coast, a
  canyon, a forest, pillars of rock in the mist, a fjord, a glacier or a basalt beach, in the light of
  the sun, the moon and the stars as they stand over you. One picture goes over into the next. It can
  have the weather of the town you set in the calendar. Your own wallpaper comes back when you turn it
  off or exit the dock. It is off by default.
- Dock settings have three more groups: Wallpaper, Windows, and Cards and panels.
- The number a program puts on its icon is drawn by the dock, sharp and in its own style.
- Fixed: the number on an icon could stay after the program had taken it off.
- Fixed: Run in the launchpad's menu did nothing.
- Fixed: a message in the calendar's settings was cut off.

## 0.3.0 - 2026-12-25

- A click on the clock opens a calendar of the dock's own, with the month and the events of a day.
  It shows your calendars from Google, Outlook, iCloud or any other that gives an iCal address: copy
  the address, then choose "Add the copied address" behind the gear. Windows' notifications are one
  click further.
- The calendar can show the weather of a town you choose. It comes from Open-Meteo.com and is off
  until then.
- The volume keys and a laptop's brightness keys can show a panel of the dock's own, also over a
  full-screen film. "Volume and brightness panel" in Dock settings turns it on; it is off by default.
- Dock settings are shorter: the sizes and Start at sign-in stay in view, the rest folds out under
  Dock and windows, Keyboard and Updates.
- Minimized windows shrink into their icon, and come out of it on a click. "Minimize animation" in
  Dock settings also has Genie, which pours them in along a curve, and Off. Windows' own animation
  for minimizing and maximizing is off while the dock runs and comes back on Exit. "Show desktop"
  puts all windows away at once, without it.
- A program started from the dock or the launchpad grows out of its icon. It follows "Minimize
  animation" in Dock settings.
- "Rounded system menus" in Dock settings gives the right-click menus of the desktop, File Explorer and
  many programs round corners, a little transparency and a soft opening. Their entries work as
  before. It is off by default.
- A card in the middle of the screen can show each Bluetooth device that connects, with its name and
  charge. AirPods rise out of their case, with the charge of each one. When a device disconnects, a
  card says so, and AirPods go back into the case. "Bluetooth connection card" in Dock settings
  turns it on; it is off by default.
- Resting on an app shows its windows with larger pictures, round corners and the app's icon beside
  the title. The panel glides from one app to the next.
- The hidden icons, Dock settings, menus and the calendar open and close softly, groups of settings
  unfold and switches slide.
- Right click on the launchpad's icon opens Run, Terminal, Task Manager, Settings, Control Panel,
  Device Manager, Disk Management and other parts of Windows.
- The menu of File Explorer has your folders, This PC and the drives.
- Launchpad: the power button's menu has Hibernate when the PC can hibernate and it is turned on.
- Launchpad: next to the power button are your account, with its settings, Lock and Sign out, and
  a gear that opens Windows' settings.
- The dock keeps less memory after the launchpad has closed.
- The menu of an app shows what the app itself offers on the taskbar, such as a private window or
  a new chat.
- "Exit" is no longer in the menus of apps, where it ended the dock. "Exit Litebrisk Dock" is in
  the menu of the launchpad's icon.
- Win+Space can show the keyboard layouts in a panel of the dock's own. "Language panel on
  Win+Space" in Dock settings turns it on; it is off by default.
- Fixed: after the hidden icons or Dock settings were closed with the arrow or Esc, typing did not
  go back to the program in front.
- Fixed: with the hidden icons, Dock settings or the launchpad open, Alt+Tab, Win+Space and Win+1 to
  9 went to Windows.
- Fixed: the first time the launchpad opened, the desktop showed through it for a moment before
  the softened wallpaper came.
- Fixed: the "Show desktop" corner to the right of the clock did nothing.
- Fixed: the dock could stay over a film that a browser or a player made full screen in the window
  it had, or come back on a click on the player's controls.
- Fixed: letting go of the Windows key after a shortcut such as Win+P or Win+Space opened the
  launchpad.

## 0.2.0 - 2026-12-23

- The Windows key opens and closes the launchpad while the dock runs. Shortcuts such as Win+E
  work as before, and Ctrl+Esc opens the Start menu. "Win key opens launchpad" in Dock
  settings turns this off.
- Alt+Tab with live pictures: the dock's own window switcher. Tab, the arrows, the wheel or the
  pointer select, letting go of Alt or a click switches, Q or a middle click closes a window,
  Esc cancels. Off by default; the switch is in Dock settings. Games and other full-screen
  programs keep Windows' switcher.
- The network and the sound have buttons of their own next to the battery: one opens the list
  of networks, the other has sliders for the volume of the PC and of each program. Quick
  settings has its own button.
- Launchpad: a page can have free room at its end; programs from the next page no longer move
  up to fill it. Drag a program past the last page to start a new one.
- Launchpad: right-click a program and choose Hide to take it off the grid. The search still
  finds it, and Unhide brings it back.
- The recycle bin stands at the end of the dock, behind a thin line. A click opens it, a right
  click offers to empty it, and Dock settings has a switch that takes it off.
- The launchpad's icon in the dock is a white grid on blue and violet.
- The dock goes out of the way of games and other full-screen programs more reliably: also when
  it is started or restarted during a game, and it returns when you switch to another window.
- Virtual desktops: opening a program from the launchpad no longer jumps to another desktop. A
  pinned program that runs on another desktop has a faint dot, and its menu goes to its windows
  there.
- The keyboard layout is shown in lighter letters.
- The battery shows the charge in percent next to a smaller sign (Dock settings has a switch for
  it), and the notification area keeps its shape when a sign changes.
- Updates: the dock can look for a newer version once a day and show a sign next to the clock.
  A click downloads and installs it, and the new dock takes over from the old one without the
  taskbar coming back. It can also install by itself while nobody uses the PC. Both are off
  until you turn them on in Dock settings.
- Every monitor has a dock with the same apps, with the notification area on the main one. The
  switch is in Dock settings.
- Badges and progress that programs put on their taskbar button show on their icon in the dock.
- Drop files on an app in the dock to open them with it.
- The menu of an app has New window, Run as administrator, Show in folder and the files it opened
  last. A middle click opens another window.
- Apps that are not pinned come back to the place you dragged them to.
- Launchpad: the search also finds your files and pages of Windows' settings, and works out sums.
- Launchpad: a power button with Lock, Sleep, Sign out, Restart and Shut down.
- The battery's menu has a slider for the brightness of the PC's own screen and Keep awake.
- A click in the bottom right corner shows the desktop.
- Win+1 to 9 open apps by their place in the dock and Win+T moves over it with the arrows. Off by
  default; the switch is in Dock settings.
- Fixed: an icon dragged along the dock jumped back to its place while it was still held.
- The dock appears with its icons at once after sign-in, without parts coming in one by one.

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
