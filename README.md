<p align="center">
  <img src="docs/images/litebrisk-dock-logo.png" width="96" height="96" alt="Litebrisk Dock logo">
</p>

<h1 align="center">Litebrisk Dock: a lightweight, open-source dock for Windows 11</h1>

<p align="center">
  <b>A macOS-style dock and launchpad in place of the taskbar. One 3 MB program, about 16 MB of memory.</b><br>
  A fast, native taskbar replacement written in Rust, for people who like a smooth dock
  but not a browser engine running behind it.
</p>

<p align="center">
  <a href="https://github.com/thirisnospoon/litebrisk-dock/releases/latest"><img src="https://img.shields.io/github/v/release/thirisnospoon/litebrisk-dock?include_prereleases&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2011%20x64-blue" alt="Platform: Windows 11 x64">
  <img src="https://img.shields.io/badge/license-GPL--3.0-green" alt="License: GPL-3.0">
</p>

<p align="center">
  <b><a href="https://github.com/thirisnospoon/litebrisk-dock/releases/latest">Download for Windows 11</a></b>
  · <a href="https://litebrisk.com/">Website</a>
  · <a href="docs/features.md">Features</a>
  · <a href="#frequently-asked-questions">FAQ</a>
  · <a href="#building-from-source">Build from source</a>
</p>

![Litebrisk Dock on Windows 11: icons grow under the pointer as it moves along the dock](docs/images/litebrisk-dock-demo.webp)

| | Litebrisk Dock 0.4.1 | Limit checked before each release |
|---|---|---|
| Size of the program | **2.96 MB** | 3 MB |
| Process start to the dock on screen | **147 ms** | 150 ms |
| Memory while idle (private working set) | **16.5 MB** | 25 MB |

<sub>Median of three launches on one laptop, details in [Performance and memory usage](#performance-and-memory-usage).</sub>

Litebrisk Dock is a free, open-source dock for Windows 11. It takes the place of the
taskbar on every monitor: pinned and open apps in one row with smooth magnification, a
full-screen launchpad that finds programs, files and settings, live window previews, and a
notification area with the clock, battery, sound and network. Exit it, and the Windows
taskbar comes back as it was.

It works offline, has no account and no telemetry, and keeps everything it stores in one
folder. Looking for updates is off until you turn it on.

> [!WARNING]
> **Litebrisk Dock is new (version 0.4.x).** It is tested on one laptop with one monitor, so
> expect bugs on setups we have not seen. The gaps are listed in
> [What it does not do (yet)](#what-it-does-not-do-yet). If the taskbar ever stays hidden,
> [one command](#the-taskbar-did-not-come-back) brings it back.

## Help build the dock you actually want

> [!TIP]
> **Your idea can be in the next release.** If something is missing, looks off on your
> monitor or annoys you every day,
> [open an issue](https://github.com/thirisnospoon/litebrisk-dock/issues). Every suggestion
> is read. Pull requests are welcome too, see [CONTRIBUTING.md](CONTRIBUTING.md).

Star the repository so you do not lose it, or click **Watch → Custom → Releases** to hear
when a new version is out.

## Why Litebrisk Dock?

A dock is on the screen all day, so what it costs, it costs all day.

- **Native and small.** Compiled Rust on Direct2D and DirectComposition. No Electron, no
  WebView, no .NET runtime to install.
- **Smooth.** The Windows compositor moves the icons, once per display refresh. When the
  motion settles, drawing stops: no polling and no animation in the background.
- **A replacement, not a second bar.** The taskbar is hidden while the dock runs, and
  maximized windows end above the dock. Tray icons, the clock, notifications and quick
  settings are still there.
- **Easy to leave.** Exit gives the taskbar back with its auto-hide setting as it was. A small
  supervisor process does the same if the dock keeps crashing.
- **Private.** No telemetry and no account; the network is used only for what you turn on.
  Nothing needs administrator rights.

## Features

The full list is in [docs/features.md](docs/features.md). In short:

**Dock**
- Starts with the apps pinned to your taskbar and shows the open ones with a dot. Click to
  launch, switch or minimize.
- Icon magnification under the pointer, with its size and strength set by sliders that change
  the dock as you drag them.
- Drag icons to reorder them, or up off the dock to remove them.
- A program grows out of its icon as it starts. A minimized window shrinks into its icon and comes
  out of it on a click.
- An app that wants attention hops once and gets an orange bar. Badges and progress that apps
  put on their taskbar button show on the icon.
- Right click an app for what it offers on the Windows taskbar, such as a private window or a
  new chat, and for its recent files.
- Drop a file on an app to open it with that app, or rest there while you drag: its window comes
  forward, and you drop into the chat or folder you want. Middle click opens another window.
- Turn the wheel over an app's icon to change the volume of that app alone.
- A dock on every monitor, with the tray and the clock on the main one.
- The Recycle Bin at the end of the dock, and a corner click that shows the desktop.

**Window previews**

![Live window preview above a dock icon](docs/images/litebrisk-dock-preview.png)

- Rest the pointer on an icon to see the app's windows, live. Click one to go to it, or close
  it there.
- Alt+Tab with live pictures, Win+1 to 9 for the apps in the dock, and panels of the dock's own
  for keyboard layouts on Win+Space and Alt+Shift and for the volume and brightness keys. All are
  off until you turn them on.

**Launchpad**

![The launchpad: installed programs in a full-screen grid with search](docs/images/litebrisk-dock-launchpad.png)

- Every installed program on the whole screen. Press the Windows key to open it, then start
  typing to search.
- The search also finds your files by name and pages of Windows' settings, and works out sums
  such as `12*(3+4)`.
- Your account, Windows' settings, and a power button to sleep, hibernate, restart or shut down.
- Your own order and folders: drag an icon onto another to make a folder.
- System tools and other programs' installers and settings go to a folder named Tools, out of
  the way.

**Notification area**

![The notification area: keyboard layout, network, sound, battery and clock](docs/images/litebrisk-dock-status.png)

- Other programs' tray icons, with the ones you choose next to the clock and the rest under
  an arrow.
- Keyboard layout, network, sound and battery. Click the sound for the volume of the PC and of
  each program, and the battery for the Windows power mode, the brightness and Keep awake.
- The clock opens a calendar with your events from Google, Outlook, iCloud or any calendar with an
  iCal address, and the weather if you choose a town.
- A card shows each Bluetooth device that connects, with its charge, once you turn it on.
  AirPods rise out of their case.
- Notifications as cards in the dock's style, and two bars for the processor and the memory. Both
  are off until you turn them on.

**Desktop**

![Four of the living wallpaper's nine landscapes: mountains, a volcano, pillars of rock and a glacier](docs/images/litebrisk-dock-wallpaper.webp)

- A living wallpaper: nine landscapes in the light of the sun, the moon and the stars as they stand
  over you, and with the weather of your town if you like. Your PC draws the pictures itself, a few
  an hour, and nothing runs in between. Off until you turn it on.
- Space on a selected file shows it without opening a program: pictures, PDF, films, sounds and
  text. Off until you turn it on.

### What it does not do (yet)

- Windows 11 x64 only: no Windows 10 and no ARM build.
- Several monitors and scales other than 100% are supported but not tested on real hardware.
- Dark only, whatever the Windows theme is.
- Badges of Microsoft Store apps do not show.
- Microsoft Store apps pinned to the taskbar are not imported. Open one and choose Keep in
  dock.
- Screen readers do not see the dock's icons and menus.

## Performance and memory usage

Measured with `cargo xtask budget` on the release build: Windows 11 Pro, AMD Ryzen 7 7735HS,
28 GB RAM, one 1920×1200 monitor at 125%.

| Metric | 0.4.1 | Limit |
|---|---|---|
| `litebrisk-dock.exe` size | 2.96 MB | 3 MB |
| Process start to the window on screen, median of three | 147 ms | 150 ms |
| Dock process, idle, private working set | 16.5 MB | 25 MB |
| Supervisor process, private working set | 1.5 MB | 3 MB |

- The start depends on what else the PC does: medians of three launches have gone from 103 to
  184 ms on a nearly empty battery with other work running.
- The dock wakes only for a reason: input, a window that opens or closes, a tray icon that
  changes, the clock's next minute.
- The method and the limits are in [docs/budget.md](docs/budget.md).

## Litebrisk Dock and the Windows 11 taskbar compared

| | Litebrisk Dock | Windows 11 taskbar |
|---|---|---|
| Icon magnification | Yes | No |
| Icon size | 32 to 96 pixels, by slider | A choice of presets |
| All programs | Full-screen launchpad with folders | Start menu |
| Search | Programs, file names, settings, sums | Also file contents and the web |
| Tray icons, clock, calendar, quick settings | Yes; the panels are Windows' own | Yes |
| Power mode | A click on the battery | In Settings |
| Live window previews | Yes | Yes |
| Badges and progress on icons | Yes, but not of Store apps | Yes |
| Several monitors | All of them | All of them |
| Source | Open, GPL-3.0 | Closed |

## Download and installation

**Requirements:** Windows 11, 64-bit (x64).

The [latest release](https://github.com/thirisnospoon/litebrisk-dock/releases/latest) has two
downloads, the same Litebrisk Dock in both:

- **`litebrisk-dock-<version>-setup.exe`** installs it for your account, with no
  administrator rights, and starts the dock. The one thing it asks is whether the dock starts
  when you sign in. A newer setup updates it in place and keeps your settings.
- **`litebrisk-dock-<version>-windows-x64.zip`** runs without installing: unpack it anywhere
  and start `litebrisk-dock.exe`.

The files are not signed with a code-signing certificate yet, so SmartScreen may warn on
first run. Compare the file with `SHA256SUMS` from the release, then choose "More info" →
"Run anyway":

```powershell
Get-FileHash .\litebrisk-dock-0.4.1-setup.exe
```

To remove it, use Settings > Apps > Installed apps. The taskbar comes back, and your settings
stay in `%USERPROFILE%\Litebrisk Dock` unless you choose to delete them.

Everything that can be set is in [docs/settings.md](docs/settings.md).

### The taskbar did not come back

It should, even after a crash. If it does not, run this in the dock's folder
(`%LOCALAPPDATA%\Programs\Litebrisk Dock` when it was installed):

```powershell
.\litebrisk-dock.exe --restore-taskbar
```

Then please [tell us what happened](https://github.com/thirisnospoon/litebrisk-dock/issues).

### Building from source

You need Windows 11 x64 and Rust with the MSVC toolchain; the version is pinned in
`rust-toolchain.toml`.

```powershell
git clone https://github.com/thirisnospoon/litebrisk-dock
cd litebrisk-dock
cargo run --release -p litebrisk-dock
```

`cargo xtask dist` builds the setup and the zip into `dist`.

## Architecture and technology

Two processes from one executable: the dock, and a supervisor that restarts it after a crash
and gives the taskbar back if it keeps crashing. The window is plain Win32 with
DirectComposition, Direct2D and DirectWrite, called from Rust through the
[`windows`](https://github.com/microsoft/windows-rs) crate.

| Crate | Purpose |
|---|---|
| `litebrisk-dock` | The dock, the launchpad and the supervisor |
| `domain` | Magnification, springs, layout, restart policy: rules without I/O |
| `platform` | Every Windows API call and all `unsafe` code |
| `store` | Settings, the taskbar journal, the launchpad's order, logs |
| `calendar`, `weather` | Reading calendars and forecasts, without I/O |
| `scenery` | The landscapes of the living wallpaper and their shaders |
| `setup` | The installer and uninstaller |
| `update` | The check for a newer version, its signature and the download |
| `product` | The product's name and paths, shared by the dock and the setup |

[docs/architecture.md](docs/architecture.md) explains how they fit together, and
[docs/adr](docs/adr) why they are the way they are.

## Frequently asked questions

**What is Litebrisk Dock?**
A free, open-source dock and app launcher for Windows 11 that replaces the taskbar while it
runs. It is written in Rust.

**How do I get a macOS-style dock on Windows 11?**
Install Litebrisk Dock and start it. Your pinned apps appear in a dock at the bottom of the
screen, with icons that grow under the pointer. The look is its own, not a copy of macOS.

**Is there a Launchpad for Windows 11?**
Litebrisk Dock has one: the dock's first icon opens a full-screen grid of installed programs
with search, pages and folders.

**Does it work with several monitors?**
Yes. Each monitor gets a dock with the same apps; the tray and the clock are on the main one. A
switch in Dock settings keeps the dock on one monitor.

**Is it an alternative to RocketDock, ObjectDock, Winstep Nexus or MyDockFinder?**
Yes, if you want a small open-source dock made for Windows 11 that also takes over from the
taskbar. It has no skins or widgets.

**Does it hide or replace the Windows taskbar?**
It hides it while the dock runs and puts it back on exit. It changes no system files, and
Explorer keeps running: the desktop, folders and Windows shortcuts work as before.

**How much RAM and CPU does it use?**
About 16 MB for the dock and 1.5 MB for its supervisor. It draws only while something moves; see
[Performance and memory usage](#performance-and-memory-usage).

**Does it use Electron or a browser engine?**
No. It draws with Direct2D and DirectComposition, which are part of Windows.

**Does it work on Windows 10?**
No. Its frame timing uses functions that came with Windows 11.

**Is it free? Does it collect data?**
It is free under GPL-3.0. It has no telemetry and no account. It uses the
network only for what you turn on: "Check for updates" asks GitHub for the latest release once a
day; while the calendar is open, it reads the calendars you added and asks Open-Meteo.com for the
weather of the town you chose. The living wallpaper asks for that weather about once an hour, if you
turned that on.

**Does it start with Windows?**
If you turn it on, in the setup or in Dock settings. It is off by default.

## Support the project

Litebrisk Dock is free and built by one developer in Ukraine. If you like it, you can buy the
developer a coffee through a [Monobank jar](https://send.monobank.ua/jar/9awV7RDgFa) (any Visa
or Mastercard, Apple Pay or Google Pay). A star, a bug report or a mention to a colleague helps
just as much and costs nothing.

## Independence and trademarks

Litebrisk Dock is an independent project, not affiliated with or endorsed by Microsoft or
Apple. Windows is a trademark of Microsoft; macOS and Launchpad are trademarks of Apple. Other
names belong to their owners and are used only to say what the program works with or is
compared to.

## License

Litebrisk Dock is free software under the [GNU General Public License v3.0](LICENSE), with
one additional term allowed by its section 7(b): keep the credit line below (see
[NOTICE](NOTICE)). Use it for anything, fork it, change it, even sell it: just keep it open
and keep this line in the notices:

```
This software is based on Litebrisk Dock developed by Andrii Yelshyn
Original project: https://github.com/thirisnospoon/litebrisk-dock
```

Third-party components keep their own licenses, listed in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

See also [Litebrisk IDE](https://github.com/thirisnospoon/litebrisk-ide), a lightweight Python
IDE from the same author.
