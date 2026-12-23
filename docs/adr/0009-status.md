# 0009. Battery, sound and network

Accepted, 2026-12-23.

## Decision

The notification area shows the battery (when the PC has one), the sound volume and the
network. Each is read when Windows says it changed; nothing is polled.

### Battery and power mode

The battery is the charge in percent and a case filled as far. The fill is green with a bolt
while plugged in, yellow with a leaf in battery saver, red from 20% down and white otherwise.
The number is the one Windows gives; the time left is Windows' own estimate, shown as "about", and left out when Windows has none.
Between two percents, or with a charger that comes and goes, Windows gives both numbers in
turn every few seconds. So one percent back from the last step is not shown until the charge
goes further that way.

A click opens a menu with the Windows 11 power modes (Best power efficiency, Balanced, Best
performance) for the power source in use, the current one checked, and a link to Windows'
power settings.

- Charge, source and battery saver come from `GetSystemPowerStatus`, read again on
  `WM_POWERBROADCAST`. `RegisterPowerSettingNotification` asks for that message on each
  percent, on a change of source and on battery saver.
- The modes are read and written with the functions behind the lists in Settings
  (`PowerGetUserConfiguredACPowerMode` and its DC and Set forms). They need no administrator
  rights. `powrprof.dll` exports them without documentation, so they are looked up at run
  time; without them the menu has only the charge and the link.
- They are read when the menu opens, on the shell thread, and read back after a change. A
  mode that did not take stays unchecked and is logged.
- The modes are offered only when the active power plan is Balanced or made from it, as
  Settings does.
- Only a click changes the mode. This is the user's setting, not something the dock does to
  Windows while it runs, so Exit does not put it back.

The menu has two rows more:

- **Brightness**, a slider for the PC's own screen, through the documented controls of its device
  (`\\.\LCD`). It is left out on a PC without such a screen. Screens on a cable are not reached.
- **Keep awake** holds off sleep and the screen turning off (`SetThreadExecutionState`), for as
  long as it is checked. It is not stored: it ends with the dock, also when the dock restarts
  after an update. The battery's label says "kept awake" meanwhile.

### Sound and network

Each has a button of its own, and a third one opens quick settings. All signs have places of
the same width, taken from the start, so the area does not change its shape when one of them
does.

- The network opens Windows' list of networks (`ms-availablenetworks:`), and with the right
  button a link to the network settings.
- The sound opens the dock's own menu: a slider for the volume with a button beside it that
  mutes, under "Mixer" a slider for each program with sound (eight at most, those playing
  first), and a link to the sound settings. The wheel over the area's button changes the volume
  by 2% a notch. The sound page of quick settings has no address that could be opened, and
  Windows' mixer is two clicks into its settings.
- The programs are the audio sessions of the output device, by executable: a program with
  several streams has one slider, which sets them all. They are read when the menu opens; a
  program that starts playing later is in it the next time. While a slider is dragged one
  change is on its way at a time and only the latest waits.
- The speaker always shows all its waves, those above the volume faintly.

- Sound is the default output device's endpoint volume in Core Audio. Its callbacks (the
  volume, and which device is the default) queue one read on the shell thread, however many
  come before it runs.
- Network is the kind of the adapter with the best route out and whether Windows reached the
  internet, from IP Helper. `NotifyNetworkConnectivityHintChange` and
  `NotifyIpInterfaceChange` queue a read the same way.
- The network's name is asked of the Network List Manager. The Wi-Fi signal strength is not
  shown: the calls that read it count as asking for the user's location, and it would have to
  be polled.

## Alternatives rejected

- **One button for both, as on the taskbar.** It was so at first: a click meant for one of
  them opened everything, and the signs moved as the speaker's width changed.
- **A list of networks of the dock's own.** Windows' list opens by its address, and connecting
  needs passwords, which are not the dock's to ask for.
- **The WinRT connectivity and power classes.** They add an activation factory and an event
  registration per class for the same facts.
- **Switching power plans.** Windows 11 ships one plan, and custom plans hide the modes.

## Failure modes

- No output device: the sound shows as muted with "No sound device". The device callback
  brings it back.
- The audio service is not running when the dock starts: the speaker shows faintly until
  the next start of the dock.
- The network state cannot be read: the sign shows faintly.
- The battery is not known to Windows, as for a moment after waking: it is left out until
  the next message.
- The power source changes while the menu is open: the menu closes, since its modes are for
  the other source.
- Another program changes the mode: the menu shows it the next time it opens.

## Threat model

Volume and power mode are the user's own settings, writable by any program they run, so the
dock gains nothing by them; both change only on the user's input to the dock. The network's
name is shown and never logged.
