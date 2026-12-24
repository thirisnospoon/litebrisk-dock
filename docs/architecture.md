# Architecture

## Processes

```
litebrisk-dock.exe                 supervisor: single-instance lock, job object, restarts
  └─ litebrisk-dock.exe --dock     the dock: window, scene, taskbar control
       └─ litebrisk-dock.exe --icons   loads the launchpad's icons, then ends
  └─ litebrisk-dock.exe --dock --beside   after an update, for a moment: the dock taking over
```

The supervisor waits on the dock's process handle and does nothing else (ADR 0003). The dock
owns the taskbar while it runs (ADR 0002). `litebrisk-dock.exe --restore-taskbar` puts the
taskbar back from the journal and exits.

## Threads in the dock

| Thread | Does | Wakes on |
|---|---|---|
| UI | window messages, layout, composition commits, activating windows on a click | input, shell, shell hook and appbar notifications, a posted result, the compositor clock while animating |
| shell | loads icons, launches apps, reads what pins name, lists the desktop's windows, draws tray icons, saves settings, asks Task Scheduler about the start at sign-in, reads the sound, the network and the power mode | a request from the UI thread |
| tray | the notification area's `Shell_TrayWnd` window: receives programs' tray icon messages, forwards them to Explorer, does the same for badges and progress, keeps its place first in z-order | a program's tray icon message, a reorder of top-level windows, a claim from the UI thread |
| update | asks GitHub for the latest release, downloads and starts the setup (ADR 0014); exists only while it does so | nothing: it runs once and ends |
| taken keys | hears Alt+Tab for the dock's switcher (ADR 0013), Win+1 to 9 and Win+T (ADR 0016), and Win+Space (ADR 0019); exists only while one of them is turned on and no program fills the screen | every key pressed or let go |

The UI thread never waits on the shell, the disk or the tray thread. While nothing moves it
blocks in `WaitMessage`. The threads are named (`ui`, `shell`, `tray`, `taken keys`, `update`); every other thread
in the process is Windows' own (the thread pool, COM, the software rasterizer), and
`cargo xtask budget` counts them apart.

## Start

The dock draws its first frame and shows its window before it talks to Explorer: reserving
the screen edge makes Explorer move every maximized window and takes tens of milliseconds.
Then it registers the appbar, reserves the edge, and hides the taskbar. The dock is topmost,
so for that moment it is drawn over the taskbar.

At sign-in a Task Scheduler task starts the supervisor before Explorer has a taskbar. The
dock then shows itself alone and looks for the taskbar every 100 ms, for a minute at most,
before it does the rest. The tray thread starts only once Explorer's taskbar is there. ADR
0004 has the reasons.

## Open apps

The dock's window is registered with `RegisterShellHookWindow`. When a window is created,
destroyed or activated anywhere on the desktop, the UI thread asks the shell thread for the
current list of windows (about 0.5 ms), sorts them onto the pins with
`domain::apps::arrange`, and redraws only if an icon or a dot changed. A burst of events
costs at most two listings. ADR 0005 has the rules for which windows count and how they are
matched to pins.

The same registration tells when a window flashes for attention. The pictures of an app's
windows are compositor thumbnails placed on the dock's own window; the UI thread only says
where they go.

## Notification area

The window spans the monitor's width; its hit region is the row and the notification area,
so the strip between them stays clickable for the windows behind. The tray thread mirrors
programs' tray icons and wakes the UI thread only when they look different; the UI thread
shows a burst of changes together and draws the icons on the shell thread. The clock is
redrawn by a timer set to the next minute. ADR 0006 has the protocol and its failure modes.

The battery is read when Windows sends `WM_POWERBROADCAST`. Core Audio and IP Helper call
back on threads of their own; the callback raises a `platform::signal::Signal`, which wakes
the UI thread once, and the UI thread has the shell thread read the new state. ADR 0009 has
the rest.

## Launchpad

The launchpad is a second window of the dock process that exists only while it is open. The
loop in `dock::run` makes a frame for both windows and waits for the compositor if either
drew. The window has a shell thread of its own for the program list and the wallpaper, and
gets icons from a helper process, `litebrisk-dock.exe --icons`, started when the cache lacks
some; both end with the window. Launching a program and saving the order and
the cache go to the dock's shell thread, which outlives it. When there is no cache, the dock
fills it once after its start (`launchpad::gather`). The order with its folders and the
search are `domain::launchpad`; `launchpad.json` and `launchpad.cache` are read and written by
`store`. ADR 0007 has the rest.

## Monitors and settings

The main dock sits on one monitor: the one `settings.json` names by id (`monitor`), else the
primary one, and the primary one again while the named monitor is not connected. A monitor
id is the monitor's device interface path, which stays the same across restarts for the
same monitor on the same port; the dock writes the connected ids to `logs\dock.log` at
start. `icon_size` and `magnification` apply everywhere unless `monitors` has an entry for
the dock's monitor that sets them; Dock settings writes to that entry when it sets the
value, else to the general one. `magnified_size` and `bottom_margin` are general only. Placement is recomputed when the display configuration
or a scale changes.

The other monitors have a dock each, a `Dock` with a window of its own and without the
notification area. `dock::sides` keeps one per monitor, makes their frames in the same loop and
passes on what the user changes on any of them. ADR 0018 has the rest.

## Crates

| Crate | Holds | Depends on |
|---|---|---|
| `domain` | the magnification layout, springs and their clock, the hop of an icon, the restart policy, matching windows to items, the launchpad's order and search, sums | nothing |
| `platform` | every Windows API call and every `unsafe` | `domain` |
| `store` | the data folder, settings, the launchpad's order, the taskbar journal, the log | `domain` |
| `update` | newer versions: the check, the signature, the download, going back (ADR 0014) | `platform`, `product` |
| `litebrisk-dock` | the executable: supervisor, dock wiring | `domain`, `platform`, `product`, `store`, `update` |
| `product` | the product's names, shared by the app and its setup | nothing |
| `setup` | the installer and uninstaller (ADR 0008) | `platform`, `product` |
| `xtask` | `cargo xtask budget`, `dist`, `layers`, `notices`, `update-key` | `platform`, `product`, `setup`, `update` |

`build/resources.rs` embeds the manifest, the icon and the version info in both executables.

`cargo xtask layers` checks the column on the right. Only `platform` may use the `windows`
crate; only `platform` may contain `unsafe`.

## Updates

With `check_updates` on, the dock asks GitHub for the latest release a minute after its start
and then once a day. An update is installed next to the running dock: the setup renames the
files, the supervisor starts the new dock hidden, and the two hand over the tray icons, the
picture and the screen edge in turn. The previous executable stays until the new one has run
for a minute; if it does not, the supervisor puts the old one back. ADR 0014 has the protocol,
the signature and the failure modes.

## A frame

1. Input arrives (`WM_MOUSEMOVE`, `WM_MOUSELEAVE`) and updates the pointer in the model.
   Nothing is drawn yet.
2. If the model needs a frame, the loop drains pending messages, asks `domain` for the
   layout at the current time, writes each visual's transform, and commits once.
3. If an animation is still moving, the loop waits for the compositor's next tick and goes
   to 2. Otherwise it blocks in `WaitMessage`.

Bitmaps (the icons, the background slices) are drawn once per DPI and device, not per
frame.

## Device loss

The scene keeps no state that the model cannot rebuild. When a draw or commit reports the
device lost, or the Direct3D device reports a removal reason, the dock drops every
composition object, creates the device again and rebuilds the visuals from the model and the
cached icon pixels.
