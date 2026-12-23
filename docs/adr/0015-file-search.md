# 0015: Finding files, settings and sums in the launchpad

Status: accepted

## Context

The launchpad finds programs by name. The Start menu it stands in for also finds files and pages
of Windows' settings, and works out sums. Files are the hard part: something has to know their
names.

## Decision

**Files** are found by name, without an index on disk. The first search of two letters or more
walks the user's own folders (Desktop, Documents, Downloads, Pictures, Music, Videos) on the
launchpad's shell thread. The names stay in memory while the launchpad is open, so every further
letter is answered from there, and are gone when it closes.

- A walk ends after 200,000 names, 5 seconds or 24 levels, the folders nearest the top first.
  Hidden and system items, names that begin with `.` or `~`, and folders of generated files
  (`node_modules`, `__pycache__`, `target`) are passed over.
- At most 24 are shown, after programs and settings, by how well the name matches and then the
  last changed first. Files of one name have the name of their folder after it.
- On the reference PC a walk finds 23,000 names in 1.1 s the first time after a start and 0.2 s
  after that, in a debug build.

**Settings** are a fixed list of 38 pages, each an `ms-settings:` address with the words people
use for it in English, Russian and Ukrainian.

**Sums**: a query that is an expression of numbers, `+ - * / ^ %` and brackets shows its value
under the search field, and Enter copies it. `domain::calc` works it out; nothing is run.

## Rejected

- An index of our own, kept up to date: a watcher on every folder and a database, for a second
  saved once per opening. The dock would no longer be idle while files change.
- Windows Search: it needs OLE DB, is turned off on some PCs, and by default leaves out most
  folders. Its answers would differ from PC to PC.
- The file table of the disk, as Everything reads it: needs administrator rights.
- Contents of files: a different and much heavier job.

## Failure modes

- More files than the limits: those deepest in the folders are not found.
- A folder is on a server that does not answer: the walk stops at its time limit, once the call
  under way returns. Programs, settings and sums do not wait for it.
- A file is moved or deleted after the walk: opening it fails and is logged without its name.
- A page of Settings is gone in a later Windows: Settings opens at its first page.

## Threat model

Names of files are private. They are held in the dock's memory while the launchpad is open, shown,
and never logged or stored. A file opens as from Explorer, through the shell, with Windows' own
warnings, and only on a click or Enter. The icon helper gets the path of a file it is to draw,
bounded in length.
