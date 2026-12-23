# 0002. Hiding and restoring the Windows taskbar

Accepted, 2026-12-20.

## Decision

While the dock runs it owns the bottom edge. It hides the Windows taskbar with two
documented mechanisms and restores it exactly when the user exits.

1. Auto-hide, `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)`: the same switch as in
   Settings. Explorer frees the work area itself and keeps the state across sign-outs and
   restarts.
2. The taskbar windows (`Shell_TrayWnd`, and `Shell_SecondaryTrayWnd` on other monitors)
   are hidden with `ShowWindow(SW_HIDE)`, so an auto-hidden taskbar does not slide in when
   the pointer touches the edge the dock sits on.

The dock registers its own window as an appbar on the bottom edge (`ABM_NEW`,
`ABM_SETPOS`), so maximized windows end above it. It takes the edge after it hides the
taskbar, and again on every `ABN_STATECHANGE`: while the taskbar is not auto-hidden
Explorer keeps its 48 px strip, an edge taken then sits above that strip, and Explorer does
not move it when the strip frees (it sends `ABN_STATECHANGE`, not `ABN_POSCHANGED`).
Measured: taken first, the work area ended 116 px above the bottom instead of 68.

### The journal

Before the dock changes anything it writes `taskbar.json` in the data folder with the state
it found (`{"auto_hide": false}`), atomically. If the file already exists, the dock does not
write it again: an existing journal means an earlier run changed the taskbar and the file
holds the user's real state, while the current state is ours.

Restoring reads the journal, sets auto-hide to the recorded value, shows the taskbar
windows, and then deletes the journal. Every step is idempotent, so a restore interrupted
half way can run again.

On Exit the dock first stops listening to the shell (the show hook) and removes its appbar,
then restores. Restoring makes Explorer show the taskbar and move the appbars; with the hook
and the appbar gone, none of the notifications still queued can hide the taskbar again or
take the edge back.

### When it is restored

| Event | Taskbar |
|---|---|
| The user picks Exit in the dock's menu | restored by the dock, then the dock exits with code 0 |
| The session ends (sign-out, restart, shut down) | restored, as for Exit; with Start at sign-in on, left hidden with the journal in place, so the taskbar does not flash in the next session (ADR 0004) |
| The dock crashes | the supervisor restarts it (ADR 0003); the journal is untouched |
| The dock crashes repeatedly | the supervisor restores from the journal and exits |
| Uninstall | the uninstaller runs `litebrisk-dock.exe --restore-taskbar` |

### Keeping it hidden

Explorer shows the taskbar again on its own in some cases: when it restarts, when monitors
change, sometimes when Start opens. The dock re-applies the hidden state on:

- the `TaskbarCreated` message (Explorer started or restarted), after which the taskbar
  windows are new;
- `ABN_STATECHANGE`, sent to appbars when the taskbar's auto-hide setting changes;
- a WinEvent `EVENT_OBJECT_SHOW` for a window of Explorer's process whose class is a taskbar
  class (an out-of-context hook, no code in Explorer). This covers the monitor changes and
  the Start menu cases, whatever message preceded them.

Each of these is a hint: the dock finds the taskbar windows again by class and applies the
state; it never trusts the message's handle alone.

## The right side

Superseded by ADR 0006: the dock shows a notification area of its own, mirroring other
programs' tray icons while Explorer keeps them all.

## Rejected

- Replacing the shell (`Winlogon\Shell` for the user): removes Explorer's desktop, Start and
  tray along with the taskbar.
- Injecting into explorer.exe to remove the taskbar's app area: breaks with Explorer
  updates, and a crash in our code takes Explorer down.
- `SW_HIDE` alone: the work area is not freed and the hidden state is lost at every Explorer
  restart and session start, so the taskbar flashes at sign-in.
- Auto-hide alone: the taskbar slides in whenever the pointer reaches the dock's edge.
- Leaving the taskbar hidden at session end while nothing starts the dock at sign-in: the
  next session would have neither. It is left hidden only with Start at sign-in on.

## Failure modes

- Explorer is not running yet when the dock starts (early in sign-in): no taskbar window is
  found; the dock looks for one every 100 ms for a minute and after `TaskbarCreated`, then
  writes the journal and hides it (ADR 0004).
- Explorer is replaced by another shell: no `Shell_TrayWnd` ever appears; the dock still
  works and has nothing to hide.
- The journal cannot be written (disk full, folder not writable): the dock does not touch
  the taskbar and logs why. Changing state it could not restore is worse than a visible
  taskbar.
- The journal is corrupt: restore treats it as "auto-hide was off", the Windows default,
  shows the taskbar and logs it.
- The dock is killed by something other than a crash or session end (Task Manager): the
  supervisor sees a non-zero exit and restarts it, as for a crash.
- Both processes are killed: auto-hide stays on and the taskbar window stays hidden until
  Explorer restarts. Running `litebrisk-dock.exe --restore-taskbar`, starting the dock
  again, or restarting Explorer brings it back.

## Threat model

The dock changes one per-user shell setting that any user program may change, and shows or
hides windows of the user's own Explorer. No elevation, no other user's state. The journal
is in the user's data folder; a hostile edit can at worst choose the auto-hide value that is
restored, which the user can set in Settings anyway. The journal is parsed with a size limit
and anything unexpected is treated as corrupt.
