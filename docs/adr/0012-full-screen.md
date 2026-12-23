# 0012: Games and other full-screen programs

Status: accepted

## Context

The dock is above other windows, so it has to go when a game, a film or a presentation takes
the screen, and be back in its place afterwards. Explorer tells appbars about it
(`ABN_FULLSCREENAPP`). The message is easy to miss: a dock started or restarted during a game
gets none, and it does not say which window it is about.

## Decision

The dock looks for itself. A program covers the dock's monitor when its window reaches all four
edges of it and

- the user is in that window, or in a dialog of it; or
- the user is on another monitor or in a panel of Windows, and nothing but always-on-top
  windows is in front of it.

Turning to any other window on that monitor brings the dock back, as it does the taskbar. A
maximized window with a title bar is not full screen, whatever its size. For such a window, and
for one that is not on the taskbar, Explorer's message decides.

It looks when Explorer says something, when a window opens, closes or comes to the front, when
the display changes, and at its start. Games size their window a moment after it opens, so it
looks once more after 400 ms. There is no polling.

While covered the dock's window is hidden, not only behind: a window above a game can cost it
the direct way to the screen. What was open closes, nothing is drawn, and keys are not used to
read the keyboard layout. The dock shows while the launchpad is open over a game.

## Rejected

- Following Explorer's message alone: see above.
- Watching every window's size (`EVENT_OBJECT_LOCATIONCHANGE`): thousands of events a second
  while anything moves, to learn what Explorer tells anyway.
- `SHQueryUserNotificationState`: says that something is full screen, not on which monitor.

## Failure modes

- A program becomes full screen in a window that was already in front, and Explorer says
  nothing: the dock stays above it until the next window change.
- A game changes the resolution: the dock is placed for it while hidden, and again when the
  game gives the resolution back.
