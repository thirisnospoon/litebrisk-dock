# 0023: The volume and brightness keys

Status: accepted

## Context

Windows answers the volume and brightness keys with a panel of its own above the dock. It looks like
none of the dock's panels, and there is no setting that turns it off.

## Decision

A setting, off by default, shows a panel of the dock's own for both.

- A bar above the dock, on its monitor, fills up to the level, with the number at its end. It goes
  1.4 s after the last key. It takes neither the focus nor any click.
- It also shows over a film or another full-screen program (ADR 0012), at the bottom of the screen.
  Only a game that has the screen to itself (exclusive full screen) gets no panel; its volume still
  changes.

Volume:

- The dock registers volume up, volume down and mute with `RegisterHotKey`. Windows then sends them
  to the dock, whatever is in front, and shows nothing of its own. They are given back when the
  setting is turned off, and by Windows when the dock ends.
- Each press does what it does without the dock: 2% up or down, up also turns a muted sound on, and
  mute switches. Held down, up and down repeat and mute does not.
- The volume is set by the thread that already sets it for the wheel over the sound's sign.

Brightness:

- The brightness keys of a laptop go to its firmware and not to programs. Windows changes the
  brightness and shows its panel; the dock leaves the first alone and replaces the second.
- Windows tells the dock each new brightness (`RegisterPowerSettingNotification`). For a second after
  that the dock waits for Explorer to show its panel, and makes that transparent as it shows. Only
  then does the dock's panel appear: a charger, a light sensor and a slider change the brightness
  too, and Windows shows no panel for those.
- The dock hears of Explorer's windows only from a change of the brightness until the panel has
  gone. Then the panel gets its own look back.
- A dock that ends in between leaves the panel transparent. The next dock, the supervisor and
  `--restore-taskbar` look for one and give it back.

## Rejected

- Hiding Windows' panel for the volume as well: registered keys need nothing of Explorer's.
- The keyboard hook of ADR 0013 for the volume: it does not hear keys while an elevated window or one
  of the dock's own is in front. Built first and dropped.
- Showing the brightness at each change, without waiting for Windows' panel: see above.

## Failure modes

- Another program has registered one of the volume keys: the dock takes none, and the log says so.
- The volume changes other than by a key, as by a button on a headset: Windows shows its panel.
- No output device: the keys do nothing and no panel shows.
- A brightness key at the end of the range, or a screen on a cable: the brightness does not change,
  the dock hears nothing, and Windows' panel shows if it does without the dock.
- The maker of the PC shows a panel of its own for the brightness: it stays, and the dock shows none.
- A Windows update renames the panel's window: Windows' panel shows, and the dock's does not.
- Windows shows the same panel for airplane mode within a second of a change of the brightness: it
  is taken for the brightness.

## Threat model

Windows tells the dock that one of the three volume keys was pressed and nothing about any other key.
Another process can post the same message: it can change the volume without that. Of Explorer's
windows the dock reads the class, the style and the place, and changes only the opacity of one.
