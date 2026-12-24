# 0019: Keyboard layouts on Win+Space

Status: accepted

## Context

Win+Space turns to the next keyboard layout and shows Windows' own list, which looks like none of
the dock's panels and comes with a delay.

## Decision

A setting, off by default, gives Win+Space to the dock.

- Each press asks the window in front to type with the next layout, with Shift the one before,
  as a click on the layout next to the clock does. Holding the space bar does not repeat it.
- A panel in the middle of the dock's monitor shows the layouts in a row, and a frame slides to
  the one turned to. The panel stays while the Windows key is held and for 0.6 s after the last
  press, then goes. It takes neither the focus nor any key.
- The keys are heard by the hook of ADR 0013 under the same rules: it is removed while a program
  fills the screen, never waits for the dock, and leaves the keys to Windows when the dock has not
  answered for half a second. With one layout installed the space bar is left alone.
- With Ctrl or Alt held as well the keys pass.

Other ways to change the layout, as Alt+Shift, work as before and show no panel: Windows shows
none for them either.

## Rejected

- `RegisterHotKey`: Explorer has this combination and keeps it.
- Showing the panel after Windows' switch: Windows' list shows as well.

## Failure modes

- An elevated window is in front: Windows does not call the hook, and shows its own list.
- A program fills the screen: the same.
- The window in front refuses the layout: the panel shows the one asked for, and the sign next to
  the clock the one in use.

## Threat model

That of ADR 0013. The hook knows one more key code, the space bar, and reports "the next layout"
or "the one before" only when a Windows key is held.
