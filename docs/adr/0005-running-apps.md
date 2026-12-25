# 0005: Running apps

## Decision

The dock shows every app that has a window the taskbar would show: pinned apps get a dot
under their icon while they run, and running apps that are not pinned come after everything
else when they open and keep their place while other apps open and close. Clicking a running app brings
its most recent window to the front; when the app is already in front, the click
minimizes its only window, or brings its window used longest ago, so repeated clicks go
through all of them. Right click can pin a running app or unpin a pinned one.

Icons can be dragged to any place in the row, pinned and running apps alike. Dragging along
the row never pins or unpins. The order of the pins is saved; a running app that is not pinned
keeps its place between them until it closes or the dock restarts. A pinned app held an
icon's length or more above the dock shows a Remove label; dropped there it is unpinned, and
goes to the end of the row if it runs. A running app dropped there goes back. The launchpad's icon
stays first. While an icon is held the list does not change: a listing that comes meanwhile
is applied when the icon is let go, so the places under the pointer stay where they are.

### Which windows count

A top-level window counts when it is visible, not cloaked (on another virtual desktop, or
a suspended Store app), and either has no owner and is not a tool window, or asks for a
taskbar button with `WS_EX_APPWINDOW`. Windows of the dock's own process and Explorer's
desktop windows (`Progman`, `WorkerW`) never count. These are the rules the taskbar
follows; `ITaskbarList::DeleteTab` and similar per-window opt-outs are not visible from
outside and are not honoured.

Windows on other virtual desktops do not count as running here: a click on a pinned app opens
it on this desktop, as the taskbar does with its default setting. A program that allows only
one copy of itself then shows the window it has, and Windows switches to it. So that this is
no surprise, a pinned app that runs on another desktop only has a faint dot, and its menu lists
those windows under "On another desktop"; choosing one goes there. They are told from suspended
Store apps, which are cloaked alike, by `IVirtualDesktopManager`. It cannot move windows of
other programs, and the interfaces that can are undocumented and change with Windows builds.

A window of the dock that goes away while it has the focus passes it on itself, to the window
that had it before or to the desktop. Left to Windows, the focus goes to the next window in the
stack even when that is on another desktop, and the screen switches there.

### Which app a window belongs to

An app is named by its AppUserModelID when it has one, and by the full path of its
executable otherwise. A window's AppUserModelID is, in order:

1. the window's own `System.AppUserModel.ID` property, which browsers set on their web
   apps' windows;
2. the id of its process's package (`GetApplicationUserModelId`), for Store and MSIX apps;
3. `Microsoft.Windows.Explorer` for a window of Windows' own `explorer.exe`. Explorer sets
   that id for its whole process, and Windows gives other programs no way to read a
   process-wide id, so this one is supplied. Other apps that only set a process-wide id
   fall back to their executable path.

A pin is named the same way: the shortcut's `System.AppUserModel.ID` and its target path,
read through the shell. A window and a pin are the same app when both have an AppUserModelID and they are equal,
or, when either lacks one, when their executable paths are equal. Names are compared
ignoring case.

A running app that is not pinned is shown with the icon of, and pinned as, its entry in
the Start menu's app list (`shell:AppsFolder\<id>`) when it has one, else its executable.

The first start imports the taskbar's pinned shortcuts. Pinned packaged apps have no
shortcut; Windows keeps them in an undocumented registry value, which is not read. They
show while they run and can be kept from there.

### Finding out what changed

The dock registers its window with `RegisterShellHookWindow` and treats the shell hook
messages that can change the list (a window created, destroyed, replaced or activated) as a
hint: the shell thread lists the windows again and sends the whole list to the UI thread.
Title and icon redraws, which some apps send many times a second, are ignored; flashes have
their own part below. Nothing
polls. A listing that is asked for while one runs is queued once, so a burst of events
costs at most two. Listing reads window properties and opens each window's process with
`PROCESS_QUERY_LIMITED_INFORMATION` to read its image path and package; no message is sent
to another process's window, so a hung app cannot stall the list. One listing takes about
0.5 ms on the reference PC.

### Activating

The dock receives the click, so Windows lets it set the foreground window. A minimized
window is restored with `ShowWindowAsync`; then `SetForegroundWindow`. Minimizing uses
`ShowWindowAsync` too. The asynchronous calls return at once, even for a hung window.

### An app's windows

Half a second after the pointer comes to rest on a running app, its windows show above the
icon, each with its title, a live picture and a close button. A click brings that window to
the front. They go away a quarter of a second after the pointer has left both the icon and
them. The right-click menu lists the windows by title when there are several, and closes one
or all of them.

The pictures are live layers of the compositor (`platform::live_layer`, ADR 0022): it draws them
inside the panel, so they get round corners and move and fade with it, and the dock never has
their pixels. They exist until the panel has faded. A window that gives no such picture shows its
app's icon. The thumbnails of `DwmRegisterThumbnail`, the documented call, are drawn over
everything else in the window and cannot be clipped to a round shape. Titles are read with `GetWindowTextW`, which for another process returns the text
Windows keeps and does not ask the window. Closing posts `WM_SYSCOMMAND` with `SC_CLOSE`, what
the window's own close button sends, so a program still asks about unsaved work.

### Attention

A program that wants the user flashes its window's taskbar button. The shell hook tells of it
with `HSHELL_FLASH`, on every blink. The first one makes the app's icon hop and turns its dot
into a wider orange bar, which stays until the user turns to that window or it closes; the
blinks after it change nothing, so a program cannot keep the icon jumping. When a program
stops the flashing itself, Windows sends the same message as for a new title, so the bar stays.

### The keyboard layout

The notification area shows the layout of the window in front: `GetKeyboardLayout` of that
window's thread, named by its language's two-letter code. It is read again on every shell
hook message that may have changed the window in front, 100 ms after a key was used, and
100 ms after the dock asked for a change. A click asks
the window in front for the next installed layout, and the right-click menu for a chosen
one, by posting `WM_INPUTLANGCHANGEREQUEST`, which is what Windows' own switcher sends.
Pointing at the language does not make the dock the active window, so the click goes to the
window the user is typing in; the menu takes that window before it shows and gives the
focus back to it.

Windows does not tell other programs that the layout changed. Recorded over switches inside
one window: no `HSHELL_LANGUAGE`, no text services callback (`ITfLanguageProfileNotifySink`,
`ITfInputProcessorProfileActivationSink`), no registry change, and no WinEvent that comes
every time. What every way to switch has in common (Alt+Shift, Ctrl+Shift, Win+Space, the
grave accent, a key chosen in the settings) is a key, so while two or more layouts are
installed the dock registers for raw keyboard input (`RIDEV_INPUTSINK`). `WM_INPUT` is only a
hint to read the layout; what is read of the key is whether it is a Windows key (ADR 0010).
Keys within 100 ms cause one read.

## Rejected

- Polling the window list or the layout on a timer: wakes the dock while nothing changes.
- A low-level keyboard hook for the layout: it sees every key and delays each of them by the
  dock's answer.
- A WinEvent hook on every window's show and hide: one callback per tooltip and menu in
  every app, many times more wakeups than the shell hook for the same information.
- Grouping by process: browsers and Store apps put many apps in one process
  (`ApplicationFrameHost.exe`, `chrome.exe` for web apps).
- Reading the taskbar's pins from `HKCU\...\Explorer\Taskband`: an undocumented binary
  format that changes between Windows builds.
- A window of its own for the previews: the pointer's way from the icon to them would cross
  two windows, and both would have to agree on when it has left.

## Failure modes

- A window whose process cannot be opened (an elevated app, while the dock is not): it is
  named by its AppUserModelID if it has one, and left out otherwise. Activating it still
  works, as the taskbar's does.
- `SetForegroundWindow` refused (focus-stealing rules): Windows flashes the window's
  taskbar entry instead; the user clicks again.
- A window that refuses to close (an elevated one, while the dock is not): nothing happens and
  the refusal is logged.
- A minimized window has the last picture the compositor kept, or only its title.
- A window that refuses the layout request (an elevated one, while the dock is not): the
  layout stays and the indicator shows it, since it is read again.
- Keys used in an elevated window do not reach the dock while it is not elevated, and a
  program can switch the layout without a key: the indicator is right again after the next
  key or change of window.
- A program with a layout of its own per window: the indicator follows the window in front.
- The drag is interrupted (another window takes the mouse, the display changes, a program
  goes full screen, the right button): the icon goes back and nothing is saved.
- A shell hook message that never comes: the list is also read again whenever the pointer
  enters the dock, so a stale list is corrected before it is used.

## Threat model

Raw keyboard input could carry what the user types. The dock takes only the fact that a key
was used and whether it was a Windows key; ADR 0010 has the details.

The dock reads properties that any program on the desktop can read, opens other processes
only to read their image path, and activates, minimizes or closes windows only in response to
the user's click on the dock. The only input it sends is a key that means nothing (ADR 0010); the messages it sends
other programs are the layout request, to the window in front, and the request to close, to the window
the user chose. Titles can hold private text: they are shown, and never logged or stored.
