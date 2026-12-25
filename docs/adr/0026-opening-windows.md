# 0026: Programs grow out of their icons

Status: accepted

## Context

A minimized window goes into its icon and comes out of it (ADR 0022). A program that is started
just appears, since Windows' own animation of new windows is off with that of minimizing.

## Decision

The first window of a program started from the dock or the launchpad grows out of its icon in the
dock, the way a minimized one does with the chosen animation. "Minimize animation" set to Off turns
this off as well.

- Only a program that has no window yet. Another window of one that runs appears as before.
- When the dock starts a program, it notes the moment and hears of windows that show
  (`EVENT_OBJECT_SHOW`, and `EVENT_OBJECT_UNCLOAKED` for Store apps) until the window has come, for
  15 s at most. At any other time it hears of none.
- The window is the program's when it names the same app as the item, or when its process was started
  after that moment: many programs start through another one.
- The window is made transparent as soon as it is heard of, its live picture grows on the dock's own
  window over the screen, and then it is made itself again under a still copy, as in ADR 0022.
- A window that changes its size or place on the way is followed.
- A program that is not in the dock grows out of the launchpad's icon.
- Left alone: windows without a title bar, as games, splash screens and the inner windows of Store
  apps have, and the dock goes on waiting for one that has it; those that are
  see-through by themselves; those of programs with more rights than the dock; and all while a
  full-screen program covers the dock.

### Giving a window back

A window left transparent would look like a program that did not start. So each one carries a mark
(`SetPropW`) for as long as it is hidden. It is given back when the picture has grown, when anything
fails, and when the dock exits. After a crash the next dock, the supervisor and `--restore-taskbar`
look for the mark and give it back.

## Rejected

- Hearing of every window all the time, to animate programs started from elsewhere: the dock would
  wake whenever any program shows a window.
- Hiding the window as it is created, before it shows: programs still set their styles then, and
  some windows never show.
- Cloaking the window (`DWMWA_CLOAK`): Windows allows it only for a program's own windows.

## Failure modes

- The dock hears of the window late: it is seen in its place for a frame before it grows.
- A program shows a sign-in or update window first: that one grows, the main window appears.
- Another program happens to start in those seconds: its window may grow out of this icon.
- No window comes in 15 s: the program's window appears without the animation.

## Threat model

The dock reads the styles, the process and the app id of windows that show in
that time, as it does for its items (ADR 0005), and changes only the opacity of the one it hides.
Another program can set the mark on a window of its own: the dock would make that window opaque.
