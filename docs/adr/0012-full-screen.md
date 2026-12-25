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
- the user is on another monitor, in a panel of Windows or in a window without a taskbar button,
  as the controls of a player are, and nothing but always-on-top
  windows is in front of it.

Turning to any other window on that monitor brings the dock back, as it does the taskbar. A
maximized window with a title bar is not full screen, whatever its size. For such a window, and
for one that is not on the taskbar, Explorer's message decides.

It looks when Explorer says something, when a window opens, closes or comes to the front, when
the window in front begins or ceases to reach all edges of the monitor, when the pointer comes
onto the dock, when the display changes, and at its start. Games size their window a moment
after it opens, so it looks once more after 400 ms. There is no polling.

Browsers and players make a film full screen in the window they have. No window opens then, and
Explorer does not always say so. The dock follows the window in front for that
(`EVENT_OBJECT_LOCATIONCHANGE` of its process alone), compares its edges with the monitor's
when Windows reports a move, and looks only when the answer changed.

While covered the dock's window is hidden, not only behind: a window above a game can cost it
the direct way to the screen. What was open closes, nothing is drawn, and keys are not used to
read the keyboard layout. The panel of the volume and brightness keys still shows (ADR 0023).
The dock shows while the launchpad is open over a game.

## Rejected

- Following Explorer's message alone: see above.
- Watching every window's size (`EVENT_OBJECT_LOCATIONCHANGE` of all programs): thousands of
  events a second while anything moves.
- `SHQueryUserNotificationState`: says that something is full screen, not on which monitor.

## Failure modes

- A program behind the one in front becomes full screen, and Explorer says nothing: the dock
  stays above it until the next window change or until the pointer comes onto the dock.
- A game changes the resolution: the dock is placed for it while hidden, and again when the
  game gives the resolution back.
