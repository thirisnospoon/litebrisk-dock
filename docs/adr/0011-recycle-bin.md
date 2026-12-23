# 0011: The recycle bin

Status: accepted

## Context

With the desktop covered by windows the recycle bin is several clicks away. A dock is where
people coming from other systems look for it.

## Decision

The bin is the last item of the dock, behind a thin line that sets it apart from the programs.
It cannot be dragged, and nothing can be dragged past it. A switch in Dock settings,
`recycle_bin` in `settings.json`, takes it off; it is on by default.

- A click opens it as Explorer does (`shell:RecycleBinFolder`).
- Its icon is the shell's, full or empty. The shell tells the window when the bin changes
  (`SHChangeNotifyRegister`), and the icon is asked for again. What the message says is not
  used, and while one icon is on its way only one more waits, so deleting thousands of files
  costs a few icons.
- The menu has Open and, when there is something in it, Empty Recycle Bin.
- Emptying is `SHEmptyRecycleBinW` with no flags: Windows asks first, in its own words, and
  shows its own progress. The dock has no way to empty the bin without that question. The call
  waits for the answer, so it runs on a thread of its own, one at a time.

## Rejected

- Deleting files dropped on the bin: the dock is no drop target yet, and one that deletes has
  to be right about every kind of thing Explorer can drag.
- Dropping a pinned icon on the bin to remove it from the dock: it reads as deleting the
  program. Pulling the icon off the dock does it.

## Failure modes

- The bin cannot be watched: the log says so, and the icon is right as of the dock's start.
- It cannot be counted: the menu has no Empty.
- The dock ends while Windows asks: the question goes with it and nothing is deleted.
