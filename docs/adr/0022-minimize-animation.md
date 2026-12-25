# 0022: Windows go into their icons

Status: accepted

## Context

Windows shrinks a minimized window towards its button on the taskbar. The taskbar is hidden while
the dock runs, so windows shrink towards a place where nothing is.

## Decision

A minimized window goes into its icon in the dock, and a click on the icon brings it out the same
way. "Minimize animation" in Dock settings has three choices:

- **Shrink**, the default, 0.38 s: the window keeps its proportions and leans a little, its bottom
  edge ahead.
- **Genie**, 0.48 s: the sides bend towards the icon and the window slides down between
  them. All of it moves down by the same way, so lines of text are narrowed on the way but never
  squeezed or stretched in height.
- **Off**: Windows' own animation.

How it is done:

- The compositor draws the window's live picture on a window of the dock's own, over all monitors
  and under the dock. That window lets every click through and exists only while something moves.
- The genie is 48 live pictures of the window, each clipped to a slice and bent to a shape with
  slanted sides. Slices share their edges, so the sides are one line. Each goes on 1.5 pixels under
  the next: the edges are soft, and what is behind would show between them.
- A window that comes out is asked back only when its picture is in place, and lays itself out and
  draws anew then. The live picture would show that as a jerk. So the dock first copies that part of
  the screen, shows the still copy, and fades it 0.14 s after the window is back. The copy is in
  memory for that time and goes nowhere else.
- A picture that can be bent comes from `DwmpCreateSharedThumbnailVisual`, a call of dwmapi.dll
  that Explorer uses and Microsoft does not document (`platform::live_layer`). Where it is missing
  or refuses, windows are minimized without an animation.
- `domain::genie` says where the picture is at any moment.
- `EVENT_SYSTEM_MINIMIZESTART` tells of a window minimized by its own button or a key. It is
  heard after the fact: the window is gone for a frame or two before its picture shows. When the
  dock minimizes a window itself, the picture is there first.
- The window's place is the last one seen while it was in front, which is right for windows side by
  side; else what `GetWindowPlacement` says.
- A window that comes out by Alt+Tab, or because its program shows it, simply appears.
- "Show desktop" to the right of the clock puts all windows away at once, without the animation, and
  brings them back the same way.
- Four windows are animated at once; more, as with Win+M, just go. So do windows without an icon to
  go to, those on a monitor whose dock is hidden for a full-screen program, and all of them when
  "Animation effects" is off in Windows' accessibility settings.

### Windows' own animation

It would show at the same time, so it is off while the dock does this. The switch
(`SPI_SETANIMATION`) is one for minimizing, maximizing and restoring; there is none for minimizing
alone.

- Before it is turned off, `animation.json` in the data folder records that it was on. A user who
  has it off keeps it off and no file is written.
- It is changed for the session only, never in the user's profile: after a restart Windows has the
  user's value whatever happened to the dock.
- It is restored where the taskbar is (ADR 0002): on Exit, by the supervisor when the dock keeps
  crashing, and by `--restore-taskbar`, which the uninstaller runs. Turning the setting off restores
  it as well.

## Rejected

- A genie whose bottom edge sets off before the top one: it stretches the window's text in height.
  Built and dropped.
- `DwmRegisterThumbnail`, the documented call: it goes only into upright rectangles of whole pixels,
  so bent sides are steps and slow motion trembles.
- `DWMWA_TRANSITIONS_FORCEDISABLED` on every window: a change in windows of other programs that a
  crash would leave behind, and that has to be made again for every new window.
- A picture of the window taken with Windows.Graphics.Capture and drawn as a mesh: smoother edges,
  but it needs a moment for its first frame, copies the window into this process, and marks it as
  recorded.

## Failure modes

- The picture cannot be made or the device is lost: the window is minimized or restored without
  the animation, and the log says why.
- The window closes on its way: its picture goes blank and the animation ends in time.
- The program is hung and does not come back: the picture goes after 0.5 s.
- The journal cannot be written: Windows' animation stays, and the dock does not animate.

## Threat model

The live pictures are drawn by the compositor. The still copy is what the screen shows at that
moment, is never written anywhere and is dropped with the animation. The dock's window over the
screen takes no input. The events carry only a window handle, which is looked at again before use.
