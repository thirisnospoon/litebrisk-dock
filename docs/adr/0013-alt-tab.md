# 0013: Switching windows with Alt+Tab

Status: accepted

## Context

The switcher of Windows looks foreign next to the dock and jumps instead of moving. The dock
already has what a better one needs: live pictures of windows, icons and titles.

Alt+Tab belongs to the shell. `RegisterHotKey` refuses it (error 1409, already registered), and
raw input hears it but cannot keep the shell's switcher from opening.

## Decision

A setting, off by default, has the dock show its own switcher. Only while it is on, a low-level
keyboard hook (`WH_KEYBOARD_LL`) runs on a thread that does nothing else.

- The hook acts on Tab while Alt is held, without Ctrl or the Windows key. From then until Alt
  is let go it also takes the arrows, Enter, Escape and Q. Every other key passes at once. Alt
  itself always passes, so no program believes it is still held.
- The hook only sorts keys and queues a word such as "next" for the dock. It never waits for it.
  When the dock has not answered for half a second, the next Alt+Tab goes to Windows.
- While the hook runs, the dock does not read raw input (ADR 0010, ADR 0005): Windows calls no hook
  of a process that does and has a window in front, so with the hidden icons, Dock settings or the
  launchpad open its own switcher would come. What raw input told, the hook tells.
- While a program fills the screen it is in (ADR 0012) the hook is removed, not idle. Games then
  have Windows' switcher and no hook of ours in their input.
- The panel opens 120 ms after the first Tab. A shorter press switches without it.
- The panel never takes the focus, so cancelling changes nothing. The chosen window gets the
  focus at once and the motion plays over it.
- Windows are listed by last use, those on this virtual desktop only, without asking their
  programs anything. A minimized window has no live picture and shows its icon.

## Rejected

- Another combination such as Alt+Q: needs no hook, but people press Alt+Tab.
- Hooking inside other programs (`WH_KEYBOARD`): puts our code into them.
- Ending Explorer's registration from inside Explorer: injection, and gone at each restart.
- Focusing the panel: the program in front would see that it lost the focus, and full-screen
  programs minimize then.

## Failure modes

- The dock exits or crashes: Windows removes the hook with the process, and its own switcher
  works at the next press.
- The hook is too slow: Windows skips it and may remove it without a word. Its switcher returns
  until the dock restarts or a full-screen program ends.
- A window of an elevated program is in front: Windows does not call the hook, and its own
  switcher opens.
- The release of Alt is not heard, as when the screen is locked: the dock looks at the key itself
  while the panel is open and closes it without switching.

## Threat model

A low-level hook is called for every key typed in this session. One function on one thread reads
it. It compares the key code with the few above and passes on nothing else: no code of any other
key leaves that function, is kept or logged. What it hands to the dock is one of nine commands, and
of each key whether it is a Windows key and went down or up, as in ADR 0010.
Another program that injects Alt+Tab can open the switcher, as it can open Windows' own.
