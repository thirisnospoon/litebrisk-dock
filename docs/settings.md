# Settings

Icon size, magnification and the space below the dock are set in the dock itself: open the
hidden icons with the arrow next to the clock and click Dock settings. The dock changes
while a slider is dragged, and the change is saved when it is let go.

Start at sign-in is there too, off by default. It adds a task for your user to Task
Scheduler, which starts the dock sooner than Windows' startup apps. The task names the
executable where it is now: after moving the executable, turn the switch on again.

`settings.json` lives in `%USERPROFILE%\Litebrisk Dock`. The rest is set there, with the
dock closed:

```json
{
  "pins": ["C:\\Users\\you\\Desktop\\Notes.lnk", "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"],
  "icon_size": 48,
  "magnification": true,
  "magnified_size": 170,
  "bottom_margin": 6,
  "monitor": "\\\\?\\DISPLAY#DEL4321#5&1a2b3c4d&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
  "monitors": {
    "\\\\?\\DISPLAY#DEL4321#5&1a2b3c4d&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}": {
      "icon_size": 64,
      "magnification": false
    }
  }
}
```

| Key | Meaning | Default |
|---|---|---|
| `pins` | Shortcut paths or `shell:AppsFolder\<app id>` names, in order | the taskbar's pins |
| `icon_size` | Icon size at rest, 32 to 96, in pixels at 100% scale | 48 |
| `magnification` | Whether icons grow under the pointer | `true` |
| `magnified_size` | How large the icon under the pointer grows, 120 to 250, in percent | 170 |
| `bottom_margin` | Space between the dock and the bottom of the screen, 0 to 24, in pixels at 100% scale | 6 |
| `monitor` | The monitor the dock is on, by id; the primary one when absent or not connected | absent |
| `monitors` | `icon_size` and `magnification` for one monitor, by id, over the values above; Dock settings changes the monitor's own value when it has one | none |
| `tray_shown` | Tray icons kept next to the clock, in order; set by dragging them | none |

Monitor ids are written to `logs\dock.log` each time the dock starts. When the icons do not
fit on the screen they are made smaller, down to 24 pixels.

## Data folder

Everything is in `%USERPROFILE%\Litebrisk Dock`; set `LITEBRISK_DOCK_DATA` to use another
folder.

| File | What |
|---|---|
| `launchpad.json` | The launchpad's order and folders, written when you change them; delete it to go back to alphabetical order |
| `launchpad.cache` | The programs and icons the launchpad last showed, at most 48 MB; safe to delete |
| `settings.json` | pins and options |
| `taskbar.json` | the taskbar's state from before the dock hid it; exists while the dock runs, and between sessions when the dock starts at sign-in |
| `logs\dock.log`, `logs\supervisor.log` | problems and start and exit times, rotated at 1 MB; no file names or other personal data |
