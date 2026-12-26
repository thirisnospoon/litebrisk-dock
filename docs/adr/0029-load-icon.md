# 0029: How busy the PC is

Status: accepted

## Context

When a PC slows down, the reason is a few clicks and a large program away.

## Decision

"Processor and memory" in Dock settings, off by default. Two bars next to the clock show how much of
the processors and of the memory is in use; the name on hover adds numbers and the network. A click
opens a menu with the programs that use most of each, and Task Manager.

- The processes of a program count together. Programs are measured over 400 ms, begun as the pointer
  comes over the icon, so the menu opens at once.
- The memory of a program is what it has for itself (private working set where Windows tells it).
- Nothing is ended from here; Task Manager does that.

### The idle rule

This is the one thing in the dock that works while nobody touches it: the counters of the whole PC are
read every two seconds. It reads three of them, not the processes, and redraws only when a bar changes
by a pixel. It does so only while the setting is on and the dock can be seen, not under a full-screen
program. With the setting off, as it is by default, there is no timer, and the budget is measured
that way.

## Rejected

- Performance counters (PDH): several megabytes and a slow start for three numbers.
- Measuring programs all the time, to have a history: it costs what it is meant to find.

## Failure modes

- A process of another user or of the system may refuse: it is left out, so the programs need not add
  up to the bar.
- Counters cannot be read: the bars are empty, and the log says why.

## Threat model

Names of running programs are shown and never logged. Processes are opened with the right to query
only.
