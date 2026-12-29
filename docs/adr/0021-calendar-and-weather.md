# 0021: Calendar and weather on the clock

Status: accepted

## Context

A click on the clock opened Windows' notification panel, whose month shows no events. People keep
their events in Google Calendar, Outlook, iCloud and others, and look at the clock to see the day.

## Decision

A click on the clock opens the dock's own panel: the month, the events of the chosen day, and the
weather there when a town is set. "Notifications" in it opens Windows' panel; Win+N still does.

### Calendars

- A calendar is read by its iCalendar address. Google calls it "Secret address in iCal format",
  Outlook a published ICS link, iCloud a public calendar. Every service that publishes one works,
  without an account in the dock and without a program registered with Google or Microsoft.
- Read only. The dock cannot change a calendar with such an address.
- Two buttons open the settings of Google Calendar and Outlook in the browser. The user copies the
  address there and presses "Add the copied address". The clipboard is read on that
  click and at no other time. The address is tried first and saved only when a calendar comes back.
- Whoever has the address can read the calendar, so it is a secret: it is kept in Windows
  Credential Manager under `<product>/calendar/<number>`, never in `settings.json` or the log.
- Events are kept in memory only, those over more than a year ago not at all. After a restart they
  are fetched when the panel opens.

### Weather

- From Open-Meteo, which needs no key. Off until the user types a town and picks it from the
  answers. The town and its coordinates are in `settings.json`; the place of the PC is not looked
  up. The request has the coordinates to two decimals, nothing about the user or the PC.
- In Fahrenheit when the country set in Windows is one that uses it, else in Celsius. The regional
  format does not decide: many people keep the American one elsewhere.
- Its data are under CC BY 4.0, so the panel names Open-Meteo. Its free service is for
  non-commercial use, which this program is.

### When the network is used

Only while the panel is open: a calendar is asked again when its copy is older than 15 minutes, the
weather when older than 30. Nothing is asked in the background, so there are no reminders, and
closing the panel cancels what is under way. With no calendar and no town nothing is asked at all.

Requests go through `platform::http`: HTTPS only, no cookies, a time limit of 15 seconds, at most
8 MB for a calendar and 256 KB for the weather. They run on their own thread.

### Reading

The `calendar` crate reads the file and works out repeated events. It has no I/O and no
dependencies. Time zones come from the file, which describes the ones it uses; a name it does not
describe is taken as the time here. A rule with a part that is not supported (hours, numbered
weeks, days of the year) shows its first event only.

## Rejected

- Signing in with Google or Microsoft: needs a registered program, a review by Google for calendar
  access, a client secret in public source and refresh tokens to keep. It would bring private
  calendars without a copied address, and editing, which a dock does not need.
- Windows' own calendar store: the program that filled it is gone.
- The town from the IP address or Windows' location: neither is needed for a town that rarely
  changes.
- A cache of events on disk: private data in a plain file, to save a second.

## Failure modes

- No network or an error: the last events stay and the panel says which calendar could not be read.
- An address that was withdrawn answers 404; the calendar's row says so and can be removed.
- An address that is not a calendar is refused when it is added.

## Threats

- **A hostile calendar.** Its server is chosen by the user but not trusted: the size, the number
  of events, the length of a title and the steps spent on rules are bounded, titles lose control
  characters, and links in events are not read. The work is off the UI thread.
- **The address leaks.** Not logged, not shown after it is added, not part of any debug output.
  Redirects may only go to HTTPS. A program running as the user can read Credential Manager; it
  could read the browser's session as well.
- **Someone else's address on the clipboard.** Adding needs a click, and shows the calendar's name.
- **Removal.** Removing a calendar deletes its address. Uninstalling the dock leaves the addresses,
  as it leaves the data folder.
