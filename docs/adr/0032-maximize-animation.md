# 0032: Windows' own animation for maximizing

Status: accepted

## Context

The dock minimizes windows with an animation of its own and turns Windows' off for that (ADR 0022).
Windows has one switch for minimizing, maximizing, restoring and putting windows beside each other, so
a window that was maximized jumped to its new size.

## Decision

The switch is off as before, and on for the moments in which a window is about to be maximized or
restored with the mouse: from a press on a title bar or its middle button until 0.7 s after it is let
go, which covers a double click and a window dragged to an edge. Any other press turns it off at once,
the button that minimizes included.

- The press is heard by raw input, on a thread of its own that sleeps otherwise. Windows tells of every
  move of the mouse as well; the thread throws those away. Nothing runs while the mouse rests.
- What is under the pointer is asked of the program with `WM_NCHITTEST`, for 50 ms at most.
- It is done only while the dock keeps the switch off and only for a user who had it on. The thread ends
  before the switch is given back.

## Rejected

- An animation of the dock's own, as for minimizing: it hears of the new size when the window already
  has it, so the window would show large, then small, then grow.
- `EVENT_SYSTEM_CAPTURESTART` for the press: Telegram minimizes without it.
- The switch on all the time and off for a press on the button that minimizes: a window minimized any
  other way would show both animations at once.
- A low-level mouse hook: Windows would wait for the dock with every move of the mouse.

## Failure modes

- A program does not say that its button is one, or a window is maximized with the keyboard: it is
  maximized at once, as before.
- Raw input cannot be had: the same, and the log says why.
- The dock crashes while the switch is on or off: the journal of ADR 0022 gives it back.

## Threat model

The thread learns when the mouse is pressed and, for the main button, what kind of place it is on.
None of it is kept or written.
