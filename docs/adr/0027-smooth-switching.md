# 0027: One window takes another's place softly

Status: accepted

## Context

A window that is not minimized jumps in front of the others when it is chosen in the dock or with
Alt+Tab. Windows has no animation for that.

## Decision

"Smooth window switching" in Dock settings, on by default. The chosen window fades in over the ones
that cover it, in 180 ms, and grows by a few percent when it was hidden altogether.

- For a click on an icon, on a picture of a window and on an entry of its menu, for repeated clicks
  between the windows of an app, and for the dock's own Alt+Tab.
- The dock lays live pictures of the windows in front over the screen, as in ADR 0022, and has the
  real window come forward under them as soon as they are on the screen. It has the keyboard from
  then on; only the picture lags behind.
- Another switch before the end takes the place of the first one.
- The pictures go when the window is in front, or after 400 ms if it is not.
- No animation when less than a twentieth of the window was covered, when more than six windows are
  in the way, when it fills a monitor as a game does, and while a full-screen program covers the dock.

## Rejected

- Fading the real window with `WS_EX_LAYERED`: programs that draw with a swap chain of their own
  flicker or turn black.
- Animating windows clicked directly and switches between virtual desktops: Windows has brought the
  window forward by the time the dock hears of it.

## Failure modes

- A program refuses to come forward: the pictures go after 400 ms and all is as before.
- The dock crashes: its window goes with it, and the real windows were never changed.

## Threat model

Live pictures come from the compositor, as for the previews. The dock reads no pixels of other
programs, and nothing is kept.
