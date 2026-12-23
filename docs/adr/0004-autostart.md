# 0004. Starting at sign-in

Accepted, 2026-12-22.

## Decision

Dock settings has a switch, Start at sign-in, off until the user turns it on. On, it
registers a task in Task Scheduler with a logon trigger for this user; off, it deletes the
task. The task is the only record: nothing about it is kept in `settings.json`, so the
switch cannot disagree with what Windows will do.

The task, `Litebrisk Dock <user SID>` in the root folder:

- runs this executable (the installed one when the setup turns it on) without arguments, that is, the supervisor (ADR 0003);
- runs as the user in the user's session, with no elevation (`InteractiveToken`,
  `LeastPrivilege`), and only when this user signs in;
- has priority 5. The default, 7, starts the process below normal priority, and every
  program launched from the dock would inherit that;
- runs on battery and has no time limit. The defaults stop a task on battery and after three
  days.

The name has the SID because the root folder is shared by the users of the machine.

The switch shows on when the task exists, is enabled and names this executable. A task left
by a copy in another folder shows as off; turning the switch on points it here.

Task Scheduler is asked on the shell thread (about 70 ms the first time), when Dock settings
opens, when the switch is clicked and when the session ends. Never at start.

### The end of the session

With the switch on, a session end leaves the taskbar hidden and the journal in place (ADR
0002). Explorer then starts the next session with the taskbar auto-hidden, and the dock
restores the user's own state from the journal at the next Exit.

The dock asks Task Scheduler again when Windows announces the end, and waits for the answer
for at most a second when the end comes. No answer, a disabled or deleted task, or a data
folder set with `LITEBRISK_DOCK_DATA`, which the task would not get, all mean the taskbar is
restored as for Exit.

`WM_ENDSESSION` with `ENDSESSION_CLOSEAPP` is not a session end: an installer asks the dock
to close. It is handled as Exit.

### Starting before Explorer

The shell takes seconds to give an icon right after sign-in, so the dock keeps its pins' icons
in `dock.cache` and shows with them at once; the shell's own replace them when they come. The
first picture waits for the list of open windows for up to 80 ms, and the notification area has
its places for the network, the sound and the battery from the start, so nothing moves after
the dock appears except for programs that start later.

The task starts the dock before Explorer has a taskbar. The dock shows itself, then looks
for the taskbar every 25 ms for up to a minute, and again after each `TaskbarCreated`. The
message alone is not enough: it can come before Explorer has registered its shell window, by
which the dock recognizes it. When the taskbar is there the dock registers its appbar, hides
the taskbar, and only then creates the window that receives tray icons: a `Shell_TrayWnd`
that exists before Explorer's could make Explorer take the shell for already running.

## Why a task

Explorer starts the programs in the `Run` key after the desktop is ready, one after another.
On the reference PC at one sign-in:

| | Started |
|---|---|
| tasks with a logon trigger | 00:48:01 |
| `explorer.exe` | 00:48:02 |
| first program of the user's `Run` key | 00:48:09 |
| last program of the user's `Run` key | 00:48:11 |

After an earlier restart, the user's `Run` key was read at 00:04:50 and its last program was
started at 00:05:15. For that long there would be no dock, and either a taskbar that then
disappears or an empty edge.

## Rejected

- `HKCU\...\Run`: the delay above. Its advantage is the entry in Settings > Apps > Startup;
  the dock's own switch does that job.
- The Startup folder: the same delay, and a file the user can move or delete by accident.
- A service: it cannot show windows in the user's session (ADR 0003).
- Replacing the shell in `Winlogon\Shell`: ADR 0002.
- Keeping the choice in `settings.json` as well: two records that can disagree.

## Failure modes

- Task Scheduler is stopped or a policy refuses the task: the switch stays off, its label
  says so, and the log has the code.
- The executable is moved or deleted while the switch is on: the next session has no dock
  and an auto-hidden taskbar, which still slides in at the edge. Starting the dock from its
  new place and choosing Exit, or `--restore-taskbar`, brings the user's state back.
- The user disables or deletes the task in Task Scheduler: the switch shows off, and the
  session end restores the taskbar.
- The dock is started by hand as well: the second supervisor exits at once (ADR 0003).
- Windows ends the processes before the session end is handled: the journal stays, as after a
  crash.
- Uninstall: the uninstaller deletes the task as well as running `--restore-taskbar`.

## Threat model

A logon task is a common way for malware to stay on a machine, so this one appears only
after the user's click, has the product's name and a description, and runs with the user's
normal rights. A program running as the user could replace the executable the task names;
it could as well register a task of its own, so this gives it nothing. The path is the running
executable's own, escaped for the task's XML; no text from settings or other programs goes
into the task.
