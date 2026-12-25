# 0024: Softer system menus

Status: accepted

## Context

The right-click menus of the desktop, File Explorer and most older programs are drawn by Windows
(window class `#32768`). They have nearly square corners, are opaque, and look foreign next to the
dock's own. Windows has no setting for that, and the menu belongs to the program that opened it.

## Decision

"Rounded system menus" in Dock settings, off by default. The menu itself stays the one Windows made,
with its entries, submenus, keys and place. Only its look is changed:

- `EVENT_SYSTEM_MENUPOPUPSTART` tells of a menu that opened (`platform::menus`). The menu is made
  almost invisible, opacity 1 of 255, which still takes the pointer.
- A window of the dock's own above it shows the menu's live picture from the compositor
  (`platform::live_layer`, ADR 0022) in the same place, with round corners, a thin border, a little
  of what is behind showing through, and a short soft opening from where the pointer is. That
  window lets every click through and exists only while a menu is open.
- Highlights and changes in the menu show at once, because the picture is live. The dock draws
  nothing after the opening.
- Windows fades a menu in and ends that by taking its transparency away. The dock sets it again on
  each frame while the menu opens, and looks four times a second after that, which also notices a
  menu that was resized or has gone without an event.
- Closing is not animated: a menu that closes is gone, and its live picture with it.
- While a program fills the screen, menus are left alone.

Nothing is changed that outlasts a menu, so there is nothing to journal or to restore on exit.

## Rejected

- Round corners and a border set on the menu with `DwmSetWindowAttribute`: ignored while Windows
  fades the menu in, so they would jump into place 0.2 s later. No transparency either: with it, the
  corners are ignored again.
- Acrylic on the menu with `SetWindowCompositionAttribute`: accepted without any effect, the entries
  are painted over it.
- `SetWindowRgn` on the menu: jagged corners and no shadow.
- Menus of the dock's own in place of Windows': they would have to load the shell extensions of
  other programs and could not be the same.
- Code inside other programs, as theming tools do: a crash there would be the dock's fault, and
  anti-cheat software forbids it.

## Failure modes

- The picture cannot be made: the menu is made visible again and looks as Windows draws it.
- The menu belongs to a program with administrator rights: Windows refuses the change, and the menu
  is left as it is.
- The dock ends or hangs while a menu is open: that menu stays almost invisible until a click or
  Esc closes it. The next one is as usual.
- Newer menus, such as Windows 11's short one in File Explorer and those of browsers, are not of
  this class and stay as they are.

## Threat model

The events carry only a window handle, whose class is read before anything is done to it. The
picture is drawn by the compositor and never reaches the dock's memory. The dock's window takes no
input. Only the opacity of a menu is changed.
