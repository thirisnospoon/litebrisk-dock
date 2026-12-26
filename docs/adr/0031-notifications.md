# 0031: Notifications as cards and as a list

Status: accepted

## Context

Windows shows a new notification in a banner of its own and keeps it in a panel of its own. No setting
gives either to another program, and a program that reads notifications is not told how to answer them:
which chat a click opens, and what the buttons do, stays with Windows.

## Decision

### The list

"Notifications" in the dock's calendar shows a page with them, by program, the newest first. A click
opens the program and takes the notification out; the cross takes all of a program out, "Clear all"
all of them. They are read with `UserNotificationListener` when the page opens, by the thread that
reads the calendars. A click opens the program and not the message it is about, so "Open Windows' list"
and Win+N still lead to Windows' panel, where a click does.

### The cards

"Notification cards" in Dock settings, off by default. A new notification shows as a card of the dock's
with the program's icon, its name, the title and two lines of text.

- Windows still shows its banner. The dock makes it transparent, which leaves it where it is with all
  its buttons, and draws the card over it. A click goes through the card to the banner and does what
  it always does.
- Pointed at, the card stays and shows a cross, which takes the notification out. The banner's own cross
  and menu are below it and not seen, so that corner takes the pointer itself. The right button shows
  the banner, whose menu would not be seen otherwise.
- A banner with buttons, a picture or a field to answer in shows as Windows shows it. It is told by its
  height, since what a program added is not among what can be read.
- What is shown, for how long, with which sound, and that nothing is shown during a game or with Do not
  disturb on, is decided by Windows as before.
- The dock hears of the banner by `EVENT_OBJECT_UNCLOAKED` and does nothing while there is none. While a
  card shows, it looks at the pointer 20 times a second.

### Giving the banner back

The banner's window lives as long as Windows' shell and stays transparent between notifications, so
the next one does not flash. It carries the mark of ADR 0026 and is given back when the setting is
turned off and when the dock exits; after a crash the next dock, the supervisor or `--restore-taskbar`
does it.

## Rejected

- Turning Windows' notifications off and showing the dock's own: programs that ask are told that they
  are off, and nothing then reaches the list either.
- Reading Windows' database of notifications for what a click does, and doing it: an undocumented
  format, and starting other programs with arguments the dock does not understand.
- Moving the banner off the screen: Windows moves it back as it unfolds.
- `NotificationChanged`, the event for new notifications: it is only for packaged apps.

## Failure modes

- Windows changes the banner's window: it is not recognized, and Windows' banner shows as before.
- The notification cannot be read, or privacy settings forbid it: the dock shows the banner itself,
  a moment later than Windows would.
- Another small window of the same shell program is taken for a banner: as nothing new is found among
  the notifications, it is shown again.
- Several notifications at once: Windows shows one after another, and so do the cards.

## Threat model

Notifications hold what people write to each other. The dock reads them only to show them, keeps them
in memory while they show, and writes none of it anywhere: the log has only the class of an error. The
text comes from any program and any website; it is drawn on a bounded number of lines and never
followed. The id of a program goes to `ShellExecuteExW` under `shell:AppsFolder`, as pins do.
