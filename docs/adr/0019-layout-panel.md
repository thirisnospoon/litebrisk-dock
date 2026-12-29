# 0019: Keyboard layouts on Win+Space and Alt+Shift

Status: accepted

## Context

Win+Space turns to the next keyboard layout and shows Windows' own list, which looks like none of
the dock's panels and comes with a delay. Alt+Shift does the same, and shows that list while Alt is
held.

## Decision

A setting, off by default, gives both to the dock.

- Each press asks the window in front to type with the next layout, with Shift the one before,
  as a click on the layout next to the clock does. Holding the space bar does not repeat it.
- A panel in the middle of the dock's monitor shows the layouts in a row, and a frame slides to
  the one turned to. The panel stays while the Windows key, Alt or Ctrl is held and for 0.35 s after
  the last press, then goes. It takes neither the focus nor any key.
- The keys are heard by the hook of ADR 0013 under the same rules: it is removed while a program
  fills the screen, never waits for the dock, and leaves the keys to Windows when the dock has not
  answered for half a second. With one layout installed the space bar is left alone.
- With Ctrl or Alt held as well the space bar passes.
- Alt+Shift turns to the next layout when one of the two is let go and no other key was used in
  between, so Alt+Shift+Tab and shortcuts of programs stay what they are. With Alt held, each tap of
  Shift turns once more. It is the left Alt: the right one types on many layouts.
- Neither Alt nor Shift is taken from programs. Before the release the dock sends the key that means
  nothing (ADR 0010), and Windows takes the two for a longer combination and does not turn as well.
- Windows lets the user choose Ctrl+Shift or no keys instead. The dock reads that choice,
  `HKCU\Keyboard Layout\Toggle`, whenever it begins to listen, and follows it.

## Rejected

- `RegisterHotKey`: Explorer has this combination and keeps it.
- Showing the panel after Windows' switch: Windows' list shows as well.
- Turning Windows' own Alt+Shift off while the dock runs: it would do nothing in elevated windows and
  games, where the dock does not listen, nor after a crash.
- Taking Shift from programs while Alt is held: Alt+Shift+Tab and the like would lose it.

## Failure modes

- An elevated window is in front: Windows does not call the hook, and shows its own list.
- A program fills the screen: the same.
- The window in front refuses the layout: the panel shows the one asked for, and the sign next to
  the clock the one in use.

## Threat model

That of ADR 0013. The hook knows the space bar, Shift, Alt and Ctrl as well, and reports only
"the next layout" or "the one before". Of any other key it keeps that one was used, until the next
Alt or Shift.
