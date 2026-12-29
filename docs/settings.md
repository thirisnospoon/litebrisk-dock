# Settings

Icon size, magnification and the space below the dock are set in the dock itself: open the
hidden icons with the arrow next to the clock and click Dock settings. The dock changes
while a slider is dragged, and the change is saved when it is let go.

Win key opens launchpad is on by default. Off, the Windows key opens the Start menu.

Alt+Tab with live pictures is off by default. On, the dock shows its own switcher in place of
Windows'. It listens to the keyboard for that, and does not while a full-screen program is in
front; `docs/adr/0013-alt-tab.md` says what it reads.

Win+1 to 9 open dock apps is off by default too, and listens in the same way
(`docs/adr/0016-dock-keys.md`).

Language panel when switching is off by default and listens in the same way
(`docs/adr/0019-layout-panel.md`). On, Win+Space and Alt+Shift show the keyboard layouts in the
dock's own panel. With Ctrl+Shift chosen in Windows' settings, that is the one.

Minimize animation is Shrink by default, which keeps the window's proportions; Genie pours it into
its icon along a curve. Windows' own animation for minimizing is off meanwhile, and
comes back with Off and when the dock exits (`docs/adr/0022-minimize-animation.md`). For maximizing
and restoring with the mouse it stays (`docs/adr/0032-maximize-animation.md`). A program that starts grows out of its icon with the same
animation (`docs/adr/0026-opening-windows.md`).

Smooth window switching is on by default (`docs/adr/0027-smooth-switching.md`).

Notification cards is off by default. On, the dock shows its own card over a new notification and hides
Windows' banner under it (`docs/adr/0031-notifications.md`).

Space shows the selected file is off by default. On, the dock listens for Space, and a file selected in
File Explorer or on the desktop shows in a window of its own; `docs/adr/0030-quick-look.md` says what it
hears.

Living wallpaper is off by default. On, the desktop shows one of five landscapes in the light of the
hour, drawn on this PC; your own wallpaper comes back when you turn it off or exit the dock. If you
choose another wallpaper in Windows meanwhile, it turns itself off. Weather of your town, off by default
too, needs the town set in the calendar and asks Open-Meteo.com for its weather once an hour
(`docs/adr/0033-living-wallpaper.md`).

Remember window places is off by default. On, windows go back to where they were when a set of monitors
is there again (`docs/adr/0028-window-places.md`).

Processor and memory is off by default. On, the dock reads how busy the PC is every two seconds while it
can be seen (`docs/adr/0029-load-icon.md`).

Rounded system menus is off by default. On, the right-click menus Windows draws for the desktop,
File Explorer and other programs get round corners and open softly
(`docs/adr/0024-system-menus.md`).

Bluetooth connection card is off by default. On, a device that connects shows in the middle of the
screen with its charge, and one that disconnects shows without it; after AirPods connect, the dock listens to their Bluetooth messages for eight
seconds (`docs/adr/0025-bluetooth-card.md`).

Dock on every monitor is on by default. The icon size and the magnification set in the dock are
for the monitor of the main dock when it has values of its own, else for all.

Start at sign-in is there too, off by default. It adds a task for your user to Task
Scheduler, which starts the dock sooner than Windows' startup apps. The task names the
executable where it is now: after moving the executable, turn the switch on again.

`settings.json` lives in `%USERPROFILE%\Litebrisk Dock`. The rest is set there, with the
dock closed:

```json
{
  "pins": ["C:\\Users\\you\\Desktop\\Notes.lnk", "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"],
  "icon_size": 48,
  "magnification": true,
  "magnified_size": 170,
  "bottom_margin": 6,
  "every_monitor": true,
  "recycle_bin": true,
  "battery_percent": true,
  "windows_key": true,
  "alt_tab": false,
  "dock_keys": false,
  "layout_panel": false,
  "volume_panel": false,
  "minimize_animation": "shrink",
  "switch_animation": true,
  "window_places": false,
  "soft_menus": false,
  "bluetooth_card": false,
  "living_wallpaper": false,
  "landscape": "mountains",
  "landscape_weather": false,
  "notice_cards": false,
  "quick_look": false,
  "load_icon": false,
  "check_updates": false,
  "idle_updates": false,
  "monitor": "\\\\?\\DISPLAY#DEL4321#5&1a2b3c4d&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
  "monitors": {
    "\\\\?\\DISPLAY#DEL4321#5&1a2b3c4d&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}": {
      "icon_size": 64,
      "magnification": false
    }
  }
}
```

| Key | Meaning | Default |
|---|---|---|
| `pins` | Shortcut paths or `shell:AppsFolder\<app id>` names, in order | the taskbar's pins |
| `icon_size` | Icon size at rest, 32 to 96, in pixels at 100% scale | 48 |
| `magnification` | Whether icons grow under the pointer | `true` |
| `magnified_size` | How large the icon under the pointer grows, 120 to 250, in percent | 170 |
| `bottom_margin` | Space between the dock and the bottom of the screen, 0 to 24, in pixels at 100% scale | 6 |
| `every_monitor` | Whether the other monitors have a dock too | `true` |
| `recycle_bin` | Whether the recycle bin is at the end of the dock | `true` |
| `battery_percent` | Whether the charge is shown in percent next to the battery | `true` |
| `windows_key` | Whether the Windows key pressed alone opens the launchpad | `true` |
| `alt_tab` | Whether the dock shows its own switcher for Alt+Tab | `false` |
| `dock_keys` | Whether Win+1 to 9 and Win+T are for the dock | `false` |
| `layout_panel` | Whether the dock shows its own panel of keyboard layouts for Win+Space and Alt+Shift | `false` |
| `volume_panel` | Whether the volume and brightness keys show the dock's own panel | `false` |
| `minimize_animation` | How windows go into their icons as they are minimized: `"shrink"`, `"genie"` or `"off"` | `"shrink"` |
| `switch_animation` | Whether a window chosen in the dock or with its Alt+Tab fades in over the others | `true` |
| `window_places` | Whether windows go back to where they were when a monitor is connected again | `false` |
| `soft_menus` | Whether the menus Windows draws for other programs get round corners and open softly | `false` |
| `bluetooth_card` | Whether a card shows each Bluetooth device that connects | `false` |
| `living_wallpaper` | Whether the desktop shows a landscape in the light of the hour | `false` |
| `landscape` | Which one: `"mountains"`, `"volcano"`, `"coast"`, `"canyon"`, `"forest"`, `"pillars"`, `"fjord"`, `"glacier"` or `"basalt"` | `"mountains"` |
| `landscape_weather` | Whether it has the weather of the calendar's town | `false` |
| `notice_cards` | Whether new notifications show as cards of the dock's | `false` |
| `quick_look` | Whether Space shows the file selected in File Explorer | `false` |
| `load_icon` | Whether bars next to the clock show how busy the processors and the memory are | `false` |
| `check_updates` | Whether the dock asks GitHub once a day for a newer version | `false` |
| `idle_updates` | Whether a newer version is installed by itself after five minutes without input; needs `check_updates` | `false` |
| `skip_update` | The version that is not offered: skipped in the menu, or one that did not start | absent |
| `places` | Where apps that are not pinned go when they open; set by dragging them | none |
| `monitor` | The monitor of the main dock, by id; the primary one when absent or not connected | absent |
| `monitors` | `icon_size` and `magnification` for one monitor, by id, over the values above; Dock settings changes the monitor's own value when it has one | none |
| `tray_shown` | Tray icons kept next to the clock, in order; set by dragging them | none |

Monitor ids are written to `logs\dock.log` each time the dock starts. When the icons do not
fit on the screen they are made smaller, down to 24 pixels.

## Data folder

Everything is in `%USERPROFILE%\Litebrisk Dock`; set `LITEBRISK_DOCK_DATA` to use another
folder.

| File | What |
|---|---|
| `launchpad.json` | The launchpad's order and folders, written when you change them; delete it to go back to alphabetical order |
| `launchpad.cache` | The programs and icons the launchpad last showed, at most 48 MB; safe to delete |
| `dock.cache` | The pins' icons as last seen, for the dock's first picture; safe to delete |
| `settings.json` | pins and options |
| `taskbar.json` | the taskbar's state from before the dock hid it; exists while the dock runs, and between sessions when the dock starts at sign-in |
| `logs\dock.log`, `logs\supervisor.log` | problems and start and exit times, rotated at 1 MB; no file names or other personal data |
