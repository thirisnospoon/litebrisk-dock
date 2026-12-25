# 0010: The Windows key

Status: accepted

## Context

With the taskbar hidden, the dock's launchpad is where programs are found, and the Windows
key is the key people press for that. Pressed alone it opens the Start menu. It should open
the launchpad while the dock runs, and everything else about it has to stay: Win+E, Win+L and
the other shortcuts, and the Start menu once the dock has exited.

## Decision

The dock listens to raw keyboard input, which it already does to show the keyboard layout
(ADR 0005). Of each message it reads one thing: whether the key is a Windows key, and whether
it went down or up. While the hook of ADR 0013 runs, the same comes from there and the dock reads
no raw input: Windows calls no hook of a process that reads it and has a window in front. A press of the Windows key with no other key before its release opens the
launchpad, or closes it when it is open.

Windows keeps the press of its own shortcuts, as Win+P or Win+Space, from raw input and lets only
the release through. So the release of another key counts as its use, and when the Windows key is
let go first, the dock asks whether anything else is held.

Explorer opens the Start menu under the same condition. To keep it closed, the dock answers
the Windows key going down by sending the key code 0xE8, which no keyboard has and Windows
leaves unassigned. Explorer then sees a combination that means nothing. The Windows key itself
is not touched, so its shortcuts work as before.

With Ctrl, Alt or Shift held first, nothing is sent and the press does not count: such a
combination may be somebody's shortcut.

The same unassigned key is sent once more right before the launchpad opens. Windows lets a
process take the focus when it was the last to give input, and the launchpad needs the focus
to be typed into.

It is on by default and can be turned off in Dock settings (`windows_key` in
`settings.json`). Nothing is changed in Windows, so there is nothing to put back: a dock that
exits or crashes no longer answers, and the key opens the Start menu again. Ctrl+Esc opens
the Start menu at any time.

## Rejected

- A low-level keyboard hook that swallows the key: every key typed in any program waits for
  the dock's answer, a busy dock delays typing, and Windows removes a slow hook without
  saying so.
- `RegisterHotKey` with the Windows key alone: a hotkey is documented as modifiers and a key,
  and the shell owns this one.
- Turning the key off in the registry (`NoWinKeys`, `Scancode Map`): takes the shortcuts with
  it, needs a new session, and stays after the dock.
- Closing the Start menu after it opened: it flashes.

## Failure modes

- The dock is too busy to answer before the key is released: the Start menu opens too, and
  closes when the launchpad takes the focus.
- The window in front is elevated and the dock is not: Windows gives the dock neither the key
  nor the right to send one, so the Start menu opens as usual.
- Another key is let go between the press and the release of the Windows key, as in fast typing:
  the press does not count.
- The release never arrives, as when the session is locked: the next press starts anew.
- Windows drops the hook of ADR 0013 without a word: the key opens the Start menu until the dock
  restarts or a full-screen program ends.
- Raw input cannot be registered: logged, and the key opens the Start menu.

## Threat model

Raw input could carry what the user types. One function reads the message. It turns the key
code into "a Windows key" or "another key" and returns nothing else, so no other part of the
dock can know, keep or log which key was used. With the setting off and one layout installed
the dock does not listen at all.

The only input the dock sends is the unassigned key, with fixed content. The program in front
receives it as a key without a character. No other program can make the dock send anything else.
