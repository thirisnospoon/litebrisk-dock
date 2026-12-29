# 0033: Living wallpaper

Status: accepted

## Context

A wallpaper that follows the day: the light of a landscape goes with the sun of the place where the
user is, and with its weather. Films and live scenes behind the icons do this at a price paid all day.

## Decision

"Living wallpaper" in Dock settings, off by default, with nine landscapes to choose from. The dock
draws ordinary still pictures and has Windows show them, one every few minutes. Between two pictures
nothing runs.

- A landscape is a program, not a set of files. Its shape (where each point of the picture is, how it
  faces, what it is made of) is computed once for the size of the screen and kept in the data folder.
  A picture is only the light on that shape.
- Pictures are PNG files, some megabytes each and an hour of them at most. Windows packs a JPEG once
  more on its way to the desktop, and then there are blocks around the stars.
- Pictures are drawn by a process of their own, this executable with `--wallpaper`, which ends when it
  is done and gives back all its memory. It runs at the lowest priority for the processors and the
  disk, and draws in some hundred small pieces with pauses, so that it uses a few
  percent of the graphics card for some seconds. A piece that takes longer than it should means that
  something else needs the card, and the pauses grow with it.
- After a click on a landscape someone waits, so the first picture alone is drawn at the usual
  priority with short pauses. Its small picture from the settings, large and out of focus, is on the
  desktop at once, and the settings say how many percent are done. The shapes of the landscapes tried
  are kept until the next hour of pictures, so going back to one takes about a second.
- It draws the pictures of about the next hour at once, 4 to 20 of them: they change every 3 minutes
  while the sun is near the horizon, every 10 by day and 15 at night. A picture is deleted once another
  is shown.
- A thread of the dock knows which picture is due. It wakes with the dock's clock, once a minute, and
  has no timer of its own. It looks as well when the screen goes on and when a program no longer fills
  the screen.
- When the picture on the desktop is out of date by then, the first of the next ones is drawn as after a
  click, and the rest in the background. The weather of before the gap is forgotten.
- Nothing is drawn or shown while a program fills a screen or battery saver is on. While the
  processors are busy drawing waits, but not past the last picture there is.
- Shaders are compiled when the dock is built and are part of the executable.

### From one picture to the next

Windows changes the wallpaper in one step here, which is seen when the light changes with it. So the
dock covers it first: a window of its own, with a copy of what the desktop shows, lies over the
wallpaper and beneath the icons, the picture is changed below it, and it goes transparent in four
seconds and is destroyed. A thread of its own does that, because such a window ties the input of its
thread to Explorer's while it lives. With "Animation effects" off in Windows the picture changes in one step.

The window is a child of Explorer's `Progman`, between `SHELLDLL_DefView` and `WorkerW`. It is painted
once and has one opacity for all of it (`SetLayeredWindowAttributes`): with a picture from
`UpdateLayeredWindow` Windows accepts such a child and does not show it. None of this is
documented. Where a part is missing or refuses, the change is in one step as without it, and nothing
else depends on it.

### The sky

The height of the sun and the moon, and the moon's phase, are computed from the time and the place.
The direction is turned so that the sun sets within the picture and lights the front of the landscape
during the day; a camera looking north would never see the sun, and one looking south would show a dark
face all day.

The place is the town chosen for the weather in the calendar. Without one it is the centre of the
region set in Windows, with the longitude taken from the time zone where the region spans several. When
the clock is set to another part of the world than the town, the user is on a journey, and the time zone
decides.

"Weather of your town", off by default, asks the calendar's service (ADR 0021) for the town's weather
before each hour of pictures; one weather goes over into the next in some 40 minutes. Without it the
network is not used and the sky has weather of its own. Clouds and rare small things (a shooting star,
birds, an aurora) are drawn by chance from the date, so a day looks the same all day and no other day
looks like it.

### Start sets up, exit puts back

Before the first picture is shown, the user's wallpapers, one per monitor, and how they fit the
screen are recorded in `wallpaper.json`. They come back when the setting is turned off, when the dock
exits, by the supervisor after crashes, and with `--restore-taskbar`. When the wallpaper is found to be
neither the dock's nor the recorded one, the user has chosen another: the setting turns itself off and
the journal is dropped, so that nothing of theirs is overwritten. A monitor that is connected later is
added to the journal with the picture it shows. Turning the setting off deletes the folder of pictures.

## Rejected

- Drawing behind the desktop's icons all the time: it costs power all day and rests on a window of
  Explorer's that nothing documents.
- 200 finished pictures per landscape and size: 100 MB that fit neither the place nor the weather.
- Pictures from a service: they differ in everything but the hour, and need an account or a licence
  that forbids wallpaper programs.
- Direct2D effects or Direct3D pictures in the dock's own process: the graphics driver keeps memory
  for as long as the process lives.

## Failure modes

- No graphics card for Direct3D 11, or one that is reset meanwhile: the picture on the screen stays,
  the log says why, and the next try is 5 minutes later, then 10, up to an
  hour.
- The process hangs: it is killed when it has finished no picture for ten minutes in which the PC was
  awake. It writes
  to a temporary file and renames it, so a picture is whole or not there.
- No forecast, as just after sleep: it is asked for again after ten seconds and then every five minutes.
  Until it comes the last one is used for four hours, and then the sky has weather of its own, drawn
  one picture at a time.
- The shape on disk is damaged, of another version or made by other shaders: its header and size are
  checked, and it is computed again.
- The disk is full: as without a graphics card.
- Explorer hangs while the wallpaper is being covered: the dock waits a second at most and changes the
  picture without a cover. Explorer ends: its windows end with it, the cover included.
- The dock is killed while the cover is up: the window goes with the process.

## Threat model

The drawing process reads one line from the dock and writes only to the folder `wallpaper` of the data
folder. The place is not logged. It leaves the PC only as the coordinates of the town the
user named, for the forecast, when they turned that on.
Slideshows and Windows Spotlight cannot be recorded: while one is on, the setting says so and stays off.
