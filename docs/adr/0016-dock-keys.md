# 0016: The dock from the keyboard

Status: accepted

## Context

Win+1 to 9 open the apps on the taskbar and Win+T moves over them. With the taskbar hidden,
Explorer still answers both, by the order of its own pins and on a taskbar nobody sees.

## Decision

A setting, off by default, gives these keys to the dock.

- Win+1 to 9 open or bring forward the app at that place in the dock, the launchpad not counted.
  With Shift they open another window. Holding the key does not repeat it.
- Win+T gives the dock the keyboard. The arrows move along the icons and the notification area,
  Home and End go to its ends, Enter or Space clicks, Up or the menu key opens the menu, and Esc
  gives the focus back to the window that had it. What the keys are at looks as if the pointer
  were on it.
- The keys are heard by the hook of ADR 0013, which runs while either setting is on, under the same
  rules: it is removed while a program fills the screen, never waits for the dock, and leaves the
  keys to Windows when the dock has not answered for half a second.
- With Ctrl or Alt held as well the keys pass.

The setting is separate from the one for Alt+Tab, and off, because it needs a hook that is
called for every key.

## Rejected

- `RegisterHotKey`: Explorer has these combinations and keeps them.
- Reordering Explorer's pins to match the dock: changes the user's taskbar.

## Failure modes

- An elevated window is in front: Windows does not call the hook, and Explorer answers.
- The dock is asked for a place that has no app: nothing happens, and Explorer does not answer
  either.
- Icons under the arrow, in the grid of hidden ones, are not reached with the keys.

## Threat model

That of ADR 0013. The hook knows ten more key codes and reports three words for them: open,
open another, focus.
