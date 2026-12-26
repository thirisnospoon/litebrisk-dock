# 0028: Windows go back to their monitor

Status: accepted

## Context

When a monitor is unplugged, Windows moves its windows to the ones that are left. It has a memory of
its own for the way back, which often fails after sleep or in another dock of a laptop.

## Decision

"Remember window places" in Dock settings, off by default. The dock notes where the windows are for
each set of monitors, and sends them back when the same set is there again.

- A set is the monitors' ids and where they are. The last eight sets are kept, with 256 windows each.
- Places are noted when the list of windows changes and once a minute with the clock, so no timer
  is added. A window moved in the last minute may go back to where it was before.
- The dock waits 1.5 s after the monitors change, since Windows moves windows itself meanwhile, and
  looks up to three times: a window that comes to a monitor with another scale resizes itself.
- A maximized window is maximized on its monitor again, a minimized one stays minimized and opens
  there. The window in front stays in front.
- Places are kept in memory only. A window is known by its handle, which means nothing after a
  restart.

## Rejected

- Remembering across restarts by program and title: titles are what people read and write, and would
  be on the disk.
- Hearing of every move (`EVENT_OBJECT_LOCATIONCHANGE`): it comes for every pixel and every caret.

## Failure modes

- A window of a program with more rights than the dock cannot be moved and stays.
- A program that places its window itself wins after the third try.

## Threat model

The dock reads and sets the places of windows it already lists (ADR 0005). It logs how many went
back, not which.
