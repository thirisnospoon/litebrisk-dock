# 0018: A dock on every monitor

Status: accepted

## Context

Hiding the taskbar hides it on every monitor (ADR 0002), so with one dock the other monitors have
nothing at the bottom.

## Decision

Every connected monitor has a dock, unless "Dock on every monitor" is turned off in Dock
settings. One is the main dock: the one on the monitor `settings.json` names, else on the primary
one. The others are the same `Dock` with a window, a scene and an appbar of their own, in the same
process and on the same thread.

- All show the same apps in the same order, and all windows, as Windows' taskbars do by default.
- Only the main dock has what there is one of: the notification area, the clock, the settings,
  the taskbar journal, the keys, the updates and the settings file. The launchpad opens on the
  monitor where it was asked for.
- `dock::sides` opens and closes the others as monitors come and go. When the user changes
  something on one dock (a pin, the order, a setting), it hands the settings to the others, and
  the main one writes them. Exit on any of them is Exit of the main one.
- Each hides for a full-screen program on its own monitor (ADR 0012).
- Icon size and magnification can be set for each monitor in `settings.json`.

With one monitor nothing of this runs.

## Rejected

- One window across all monitors: monitors differ in scale and need not touch, and the edge is
  reserved per monitor.
- A process for each: 15 MB each, and a protocol between them for every change.
- Only the windows of that monitor on each dock: an app would then be missing where it is looked
  for. It can become a choice later.

## Failure modes

- A monitor is unplugged: its dock closes. If it was the main one's, the main dock moves to the
  primary monitor and the dock that was there closes.
- A dock cannot be opened on a monitor: logged, and the others go on.
- During an update (ADR 0014) the docks on the other monitors are gone for a moment, until the
  new main dock has taken over.

## Verified

With one monitor only: two docks at once, both on it, in a trial build. Not on two real ones, nor
with different scales.

## Threat model

Nothing new is read or listened to.
