# 0003. A supervisor process

Accepted, 2026-12-20.

## Decision

`litebrisk-dock.exe` started without arguments is a supervisor. It:

1. takes the single-instance lock (a named mutex in the session's namespace); a second copy
   exits at once with code 0;
2. creates a job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so the dock dies with the
   supervisor whatever ends it;
3. starts itself with `--dock`, suspended, assigns the child to the job, resumes it;
4. waits on the child's process handle and its own message queue with
   `MsgWaitForMultipleObjectsEx`, using no CPU;
5. acts on the child's exit:

| Child exit | Supervisor |
|---|---|
| code 0 (the user chose Exit; the dock restored the taskbar) | exits |
| anything else while the session is ending | exits without touching the taskbar |
| anything else | asks the restart policy; restarts after its delay, or restores the taskbar and exits |

The restart policy (`domain::restart`) allows 3 starts in a sliding minute with delays of
0 ms, 500 ms and 2 s. A fourth crash inside the minute is a crash loop: the supervisor
restores the taskbar from the journal (ADR 0002) and exits with a non-zero code. Every
restart and the reason it stopped are logged.

The supervisor has one hidden top-level window, created only so that Windows sends it
`WM_QUERYENDSESSION` and `WM_ENDSESSION` (message-only windows do not get them). It answers
`TRUE` and records that the session is ending.

The supervisor lowers its shutdown level by one, so at the end of a session Windows tells
the dock first and ends the supervisor, and with it the job, only after the dock has dealt
with the taskbar.

## Why

The taskbar must come back if the dock dies. A panic hook or an unhandled-exception filter
in the dock runs in the process that is failing: it cannot run after a stack overflow, a
heap corruption, a GPU driver fault inside the process or `TerminateProcess`. A separate
process that only waits is the one place that reliably sees the death.

It costs one process of about 1 MB private memory that wakes only when the dock exits or the
session ends.

## Rejected

- A Windows service: services run in session 0 and cannot show windows on the user's
  desktop; starting the dock in the user's session from a service needs `SYSTEM` rights and
  `CreateProcessAsUser`. More privilege, more code, no gain.
- Restoring on the next start only: after a crash the user is left without a taskbar until
  something starts the dock again.
- The dock supervising itself with a watchdog thread: dies with the process.

## Failure modes

- The child cannot be started (missing permissions, a broken copy): counted as a crash; the
  policy ends it with a restore.
- The supervisor itself is killed: the job kills the dock; the taskbar stays hidden until a
  restore (ADR 0002, failure modes). This is the one case nothing covers automatically.
- The child hangs instead of crashing: not detected in this version. A heartbeat would need
  the dock to wake periodically, which the budget forbids; a hang check driven by the
  supervisor sending a message with `SendMessageTimeoutW` only when asked is a possible
  later addition.

## Threat model

The child is the same executable, found through `GetModuleFileNameW` of the supervisor, with
one fixed argument and the supervisor's environment. Nothing from outside chooses the path
or the arguments. The mutex name is in the session-local namespace, so another session
cannot block this one; a program in the same session that squats on the name only stops the
dock from starting, which it could do in simpler ways.

## Later

ADR 0014 gives the supervisor a second job: on the dock's request it starts another dock from
the updated executable, watches both until the new one has taken over, and puts the previous
executable back if that fails. For this its hidden window also takes one message, a number with
no payload, from any program of the same user; the most it can cause is a restart of the dock.
