# 0006: The notification area

Status: accepted.

## Decision

While the dock hides the taskbar, it shows a notification area of its own at the right end
of the screen, in the dock's style: other programs' tray icons, a quick settings button and
the clock. ADR 0002's "the right side stays Windows' own" is replaced by this. The
sound, network and battery beside the clock have a decision of their own (ADR 0009).

### Tray icons

Programs add and change their tray icons with `Shell_NotifyIcon`, which sends a
`WM_COPYDATA` to the first top-level window of class `Shell_TrayWnd` in z-order. The dock
creates such a window of its own on a thread of its own and receives the icons. Every
message it receives is passed on, unchanged, to Explorer's `Shell_TrayWnd` (the one owned by
the shell process, `GetShellWindow`), so Explorer keeps the complete state at all times:

- the dock only mirrors; when it exits or crashes its window is gone, programs' next calls
  reach Explorer again, and nothing is lost;
- appbar messages (`SHAppBarMessage`, `WM_COPYDATA` with `dwData` 0) get Explorer's answer
  through the same forwarding, except the rectangle of `ABM_QUERYPOS` and `ABM_SETPOS`;
- `WM_COMMAND`, which `Shell.Application` posts for "Run" (401) and its like, is posted on.
  shell32 puts it in memory shared with the process that owns the first `Shell_TrayWnd`,
  which Explorer cannot read when that is the dock: it answers with success and changes
  nothing. The dock therefore sends its own two messages straight to Explorer's window, with
  memory shared with Explorer (`platform::appbar`).

Windows also posts the first `Shell_TrayWnd` an undocumented message (`WM_USER + 0xEE`) when
a window becomes full screen or stops being so, with a block of shared memory the receiver
has to free. The dock frees it and does not pass it on: the block is made for the dock's
process, and its size is not known. `ABN_FULLSCREENAPP` still comes from Explorer.

A tray icon message is answered from the dock's own icons, not with Explorer's answer.
Programs that hear `TaskbarCreated` mostly send `NIM_MODIFY` first and `NIM_ADD` only when
that fails; Explorer, which has every icon, would let the modify succeed, and the icon
would never reach the dock.

Explorer moves its taskbar to the top of the z-order whenever it rearranges it, hidden or
not, and then programs find Explorer's window first. So the window claims its place: when
it is not the first `Shell_TrayWnd`, the tray thread raises it. It does this on a WinEvent
hook for z-order changes (`EVENT_OBJECT_REORDER`, all processes: the dock hiding the
taskbar causes reorders too) and on the dock's other hints (the taskbar shown, window
events). When the window is first a claim costs one lookup.

At start the tray thread broadcasts `TaskbarCreated`, the message Explorer sends after it
restarts, so programs add the icons they already have. Explorer moves its taskbar ahead
while it takes in the same icons (they are forwarded to it), and answers sent in that
moment reach only Explorer; on one start in three a single broadcast brought 3 icons of 12.
So when the window was behind, it broadcasts again, at least 1 s after the last time and at
most three times in all; the rounds are over a few seconds after start. The limit matters:
an earlier version broadcast on every claim, Explorer and the dock took turns about five
times a second, and every program with a tray icon rebuilt it each time, which made some of
them (Lightshot, Electron programs) misbehave. After a real Explorer restart the count
starts again. The dock tells a real restart from a `TaskbarCreated` that it or another
program sent by whether Explorer's taskbar window changed.

An icon a program removes and adds again keeps its place in the row, as in Explorer. The
dock is woken only when the icons look different: one came or went, its image changed (a
copy is compared by a hash of its pixels, since programs resend the same image with every
tooltip update) or it was hidden or shown. Changes arriving in a burst are shown together,
150 ms after the last or 600 ms after the first.

As on the taskbar, icons are hidden under an arrow until the user drags one next to the
clock. The hidden icons open above the arrow inside the dock's own window, which spans the
screen's width: dragging between them and the area is a drag inside one window, with the
icon under the pointer and the area widening to make room. While they are open the window
is active, so it closes them when the user turns to another window or presses Esc. Which
icons are shown is kept in `settings.json` by a name that outlives the program's run: the
icon's GUID, else the program's path and the icon's number. An icon whose program cannot be
read stays hidden.

A program takes the focus to open its icon's menu. After a right click the hidden icons therefore
stay open while the program is in front and shows a window it did not show before the press: menus
are windows, Windows' own and those programs draw themselves. When that window has gone and nothing
else has come to the front, the dock takes the focus back, and lets the program bring a window
forward for what was chosen. The icons close as before when a window the user can turn to comes to
the front, and when no menu is seen within a second: taking the focus then could close one that the
dock does not recognize.

A click on an icon is delivered as Explorer delivers it, on release, since a press may
start a drag: the program's callback message,
in the format of the icon's `NOTIFYICON_VERSION`, after `AllowSetForegroundWindow` for the
program's process. Icon images are copied from the program's `HICON` when it is added or
changed and drawn into pixels on the shell thread. Hidden icons (`NIS_HIDDEN`) are not
shown.

### Badges and progress

A program puts a badge or progress on its taskbar button with `ITaskbarList3`. That sends its
messages to a window named by the property `TaskbandHWND` of the first `Shell_TrayWnd`, which is
the dock's. The dock sets the property to a hidden window of its own, on the tray thread. It
notes the badge, the progress and its state for each window (messages `WM_USER` + 79, 64 and 65)
and passes every message on to the window that Explorer's `Shell_TrayWnd` names. Six of the
messages carry a block of memory made for the receiver; the dock copies it into one made for
Explorer and frees the first.

Explorer's window is the first now and then, and a program that takes its badge off at such a moment
would leave it on the dock for good. So the property of Explorer's window names the dock's window too.
What it named before is kept in a second property of the same window, `LitebriskDockTaskband`, and put
back on exit, by the supervisor when the dock keeps crashing, and by `--restore-taskbar`. Both
properties go with Explorer when it restarts, and the dock sets them again.

A badge is a picture of 16 pixels as a rule. When its text (`WM_USER` + 85) begins with a number, as
"1 unread notification" does, the dock draws that number itself, which is sharp at any size.

The badge shows in the corner of the app's icon and the progress as a bar over its lower edge,
blue, orange when paused and red when it failed, with the state in words in the label. A program
that is busy without a known end has a bar that stands still, so the dock stays idle.

Once after its start the dock posts `TaskbarButtonCreated` to the windows that were open before
it, which is what Explorer sends for a new button, so programs put their marks on again.

### Clock and quick settings

The clock shows the time and the short date in the user's format (`GetTimeFormatEx`,
`GetDateFormatEx`). It is redrawn by a timer set to the next minute, and when the time,
the time zone or the regional format changes (`WM_TIMECHANGE`, `WM_SETTINGCHANGE` "intl").
No timer runs while nothing changes.

Windows' own panels open from the area through their URIs, which work while the taskbar is
hidden: quick settings (`ms-actioncenter:controlcenter/&showFooter=true`) from its button,
notifications and the calendar (`ms-actioncenter:`) from the clock. Both appear at the
bottom right, where they are on the taskbar.

A second click on the button closes its panel, as on the taskbar. Windows does not say
whether a panel is open, so the dock follows it from its own activation (`dock::flyout`):

- Notifications take the activation from the dock as they open. They close themselves on
  the press of a click outside them; when the click that activates the dock again began
  with no program's window in front, the panel was in front, and the release does not
  open it again.
- Quick settings open without the focus, and then close neither on a click elsewhere nor on
  Esc. The taskbar gives them the focus; the dock does the same: after the click it looks
  for the panel's window (`ControlCenterWindow`) every 50 ms for at most 2 s, a timer that
  runs only then, and brings it to the front once it shows. From there they behave as
  notifications do.

## Rejected

- Reading icons from Explorer's notification area: on Windows 11 it is XAML with no
  public interface for icon images; UI Automation gives names, not pictures.
- Showing the real taskbar's tray over the dock: two styles side by side, and Explorer
  moves it on its own.
- Re-raising the window on a timer, as some taskbar replacements do: it wakes the dock
  while nothing happens.
- Replacing Explorer as the shell: the start menu, the desktop and the panels would go
  with it.

## Failure modes

- Another program also hosts a `Shell_TrayWnd` (another taskbar replacement): whichever is
  first gets the icons. Messages are forwarded only to the shell's own window, so two hosts
  never pass messages back and forth.
- Forwarding to Explorer fails while Explorer restarts: the message is dropped, as it would
  be without the dock; `TaskbarCreated` from the new Explorer makes programs add their
  icons again. A hung Explorer delays a program's call by at most 4 s, the timeout of the
  forward.
- A program's message reaches Explorer in the moment before the dock reclaims its place.
  In the first seconds the next broadcast covers it. Later, after the three rounds, an icon
  a program adds in that moment shows only when the program next changes it or after
  Explorer restarts; the moment lasts as long as the hook takes to hear the reorder.
- A program's `HICON` is destroyed before it is copied: the icon shows empty until its next
  change.
- A program that blocks on its callback message: clicks are sent with
  `SendNotifyMessage`, which does not wait.
- Quick settings do not show within 2 s, or their window class changes in a Windows
  update: they stay open without the focus. A second click then does not open them again
  but cannot close them; Win+A or a click inside them does.
- While quick settings are open without the focus, Explorer's taskbar window stays ahead
  of the dock's and raising does not move it: icons that programs add then go to Explorer.
  Once the dock's window gets ahead again after more than a second, programs are asked
  once more, outside the three rounds.
- Notifications closed with Esc may leave no window in front; the next click on the clock
  is then taken for the click that closed them, and a second click opens them.
- Another program's appbar that sets its position while the dock's window is first keeps the
  place Explorer last gave it, for the reason under Decision. Registering and removing an
  appbar work.
- The layout of the appbar message is shell32's own and undocumented. If a Windows update
  changes it, the work area stops following the dock's size.
- A program found Explorer's window before the dock started and keeps it: its badge and progress
  do not show until it starts again. Store apps give their badges to Windows another way, and
  those do not show either.
- The messages behind `ITaskbarList3` are undocumented. If a Windows update changes them, the
  marks stop showing; programs do not notice.
- The tray window cannot be created: the area shows the clock and the button, and the log
  says why.

## Threat model

`WM_COPYDATA` comes from any program on the desktop. Its contents are checked for size and
layout before use (the `NOTIFYICONDATA` versions differ in size; strings are bounded and
need not be terminated), at most 256 icons are kept, and only icons, tooltips, state and
the callback target are taken from it. The dock sends programs only the messages Explorer
would send for a click. The block that comes with a full-screen change is freed only if it
can be mapped as one made for the dock: freeing deletes the atom that names it, and another
program could send the number of someone else's. Balloon notifications are not shown by the
dock; they still reach Explorer, which shows them as Windows notifications.

The messages for badges and progress come from any program as well, and name any window. Marks
are kept for 256 windows at most, a badge is copied like a tray icon, a block is copied up to
64 KB and only to the end of its mapping, and a number that names no block made for the dock is
passed on as it is.

## Verified on this machine

- 64-bit and 32-bit programs (Lightshot) reach the dock's window; 12 icons from 11
  programs and Explorer's own arrive within a second of the broadcast.
- Quick settings, notifications and the calendar open from their URIs with the taskbar
  hidden.
- A second click closes quick settings. Without the focus given by the dock they stayed
  open and a second click opened them again (recorded with a window sampler: their window
  shows while they are open and never took the foreground).
- Quick settings opened without the focus held Explorer's taskbar window ahead for 2.4 s;
  16 ms after they closed the dock's window was first again, with one more broadcast.
  Opened from the dock, with the focus, Explorer got ahead for 30 to 60 ms.
- Idle: the tray thread uses no cycles while no program changes its icon.
- Three broadcasts in a minute after start (counted by a window listening for
  `TaskbarCreated`), and the dock's window first in every sample of the next 15 s; all 12
  icons on three starts in a row.
