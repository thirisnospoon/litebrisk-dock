# Budget

A dock is always on screen, so its cost is paid all day. These limits apply to the release
build. A change that goes over one is a bug unless the pull request makes the case for
raising it.

| Measure | Limit | Measured |
|---|---|---|
| `litebrisk-dock.exe` size | 3 MB | 2.96 MB |
| Dock process created to its window visible, median of 3 | 150 ms | 134 ms |
| Dock process idle, private working set | 25 MB | 16.0 MB |
| Supervisor process, private working set | 3 MB | 1.5 MB |
| Cycles on the dock's own threads over 10 s, nothing changing | 0 | 0 |
| Cycles in the supervisor over 10 s | 0 | 0 |

Measured 2026-12-26 with the changes after 0.3.0, the living wallpaper among them, on the reference PC (Ryzen 7 7735HS, Radeon 680M,
Windows 11), 1920×1080 at 100%, with the owner's usual programs open.

The start depends on what else the PC does, so versions are compared by launching them in turn.
Nine launches each on 2026-12-24 gave a median of 129 ms (113 to 132) for a build of that day and
132 ms (122 to 135) for 0.2.0. Version 0.1.0 had 59 ms on another day and was not compared this way.
On a nearly empty battery with other work running, medians of three went from 103 to 184 ms.

## Wakeups

While nothing moves, both processes sleep: no polling, and one timer, the clock's, once a
minute on the minute. The dock's UI thread
blocks in `WaitMessage`; the supervisor blocks in `MsgWaitForMultipleObjectsEx` on the
dock's process handle.

One setting is an exception, off by default: with "Processor and memory" on, the dock reads three
counters every two seconds while it can be seen (ADR 0029). The numbers above are without it.

While the mouse moves, a thread of the dock wakes with it to hear of a press on a title bar (ADR 0032).
It sleeps while the mouse rests.

The dock wakes for input over its window, for shell and appbar notifications, when a
window on the desktop is created, destroyed or activated, when a program's tray icon looks
different, when the battery, the sound or the network changes, and, only while an animation
runs, for the compositor clock. The tray thread wakes for every tray icon message a program
sends, since it passes each one on to Explorer; a program that updates its tooltip every
second wakes that thread, not the UI thread. An animation ends when its spring settles
(position and velocity under a threshold); the loop then goes back to blocking.

Idle is measured in processor cycles per thread, not in CPU time: Windows accounts CPU time
in clock ticks of 15.6 ms, so a single short wakeup reads as a whole tick or as nothing.
The dock names its own threads (`ui`, `shell`, `tray`) and the limit applies to them. Threads
Windows starts in the process (thread pool workers, COM) are reported apart: a pool worker
left from startup retires after some idle time, which is a wakeup of its own that the dock
does not cause and cannot prevent.

An idle window lasts 10 s and never takes in the minute turning, when the clock is redrawn.
Other programs can still disturb it: a tray icon that changes how it looks wakes the dock
to draw it, and a window moving in front of another wakes the tray thread for a lookup.

## Memory

The dock draws with Direct2D on a WARP (software) Direct3D device. Its content is drawn
once per size and then only moved by the compositor, which runs in DWM on the GPU, so the
app's own device does almost no work. A hardware device would load the GPU driver into the
process: about 20 MB more committed private memory on the Radeon 680M, for no visible gain. Hardware
is the fallback if WARP cannot be created.

The heaps keep what is freed for the next request. After the launchpad has closed and after a
minimize animation the dock gives it back to Windows (`platform::memory`). Measured by hand after
two restores and three openings of the launchpad: 21 MB, where one opening left 34 MB before.

## Start

The time counted is from the system creating the dock process to its window being visible,
which follows the first commit. About 25 ms of it is the loader, about 40 ms creating the
composition and drawing devices. Taking the screen edge from Explorer and hiding the
taskbar come after the window is shown and are not counted.

## Living wallpaper

Off by default, and in a process of its own that ends (ADR 0033). Measured by hand on 2026-12-25 at
1920 x 1200: 6 pictures at the lowest priority take 40 to 48 s, 1.5 to 2 s of processor time and
105 to 115 MB of private memory. The first picture after a click takes 5 to 16 s with a new shape and
about 1 s with a kept one; a new shape needs up to 500 MB for those seconds. A shape is 60 to 100 MB on
disk, a picture 2 to 3 MB. Heat and power use were not measured.

## How

`cargo xtask budget [--build] [--exe PATH]` measures the release build on this machine. It
starts the supervisor as a user would, with `LITEBRISK_DOCK_DATA` in a temporary folder,
waits until it has written `launchpad.cache`, which only a first start does, and 5 s more, then measures idle in 10 s windows: a window in which the
pointer was on the dock, the foreground window changed, a window opened or closed, or Windows
sent every window a message, as while a battery starts and stops charging, is tried again, up to four times, because the dock rightly works then. It closes the dock as
the Exit command does and checks that the supervisor then exits with 0. The taskbar is
hidden while the dock runs; whatever happens to the measurement, it is restored afterwards.
A dock that is already running is refused.

Not measured yet: CPU while the pointer rests on the dock (the measurement must not move the
user's pointer), and one commit per compositor tick while the dock animates.
