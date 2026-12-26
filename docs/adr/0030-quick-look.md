# 0030: Space shows the selected file

Status: accepted

## Context

To see what is in a file one has to open it, in a program that takes its time.

## Decision

"Space shows the selected file" in Dock settings, off by default. Space on a file selected in File
Explorer or on the desktop shows it in a window over the others: pictures, PDF pages, films and
sounds, and text. Anything else shows its icon, name and size. The arrow keys go on moving the
selection and the window follows; the wheel turns pages and scrolls text. Space, Esc or another
window in front closes it.

### A process of its own

Files come from anywhere, and decoders of pictures, films and PDF have had holes. So
`litebrisk-dock.exe --look` shows them, a process the dock starts for each look, in a job that ends it
with the dock. A file that breaks a decoder ends the look and not the dock, and none of the memory
stays. It runs with the user's own rights: it is a wall against crashes, not a sandbox.

### Hearing of Space

- The dock listens to the keyboard as for the Windows key (ADR 0010), with raw input, which cannot
  hold a key back. Of a key it is told whether it is Space, one that types, or another, and not which.
- It starts a look only if Explorer or the desktop is in front, the focus is on the list of files,
  no name is being edited, no modifier is held, and nothing was typed in the last second: Explorer
  finds files by the first letters of their name, and a name may have a space.
- While the look is open, it takes Space and Esc for itself (`RegisterHotKey`). Its window never has
  the focus, so everything else still goes to Explorer.

### Reading

- The selection comes from Explorer through `IShellWindows`, the interface for that. The look asks
  again when Windows says the selection may have changed, not on a timer.
- Files are read on a thread of their own. Of a text 64 KB are read, pictures are decoded to the size
  they show at. A file that is only in the cloud is not read, since that would download it.
- Windows' own decoders do the work: WIC, `Windows.Data.Pdf` and Media Foundation. What it can show
  depends on the codecs installed.

## Rejected

- Explorer's preview handlers: they run code of whichever program registered them, and many are slow.
- Taking Space from Explorer with a keyboard hook: it would delay every key, and a mistake would
  take Space away from everything.
- Showing it from the dock itself: decoders and a video device would add tens of megabytes to a process
  that runs all day.

## Failure modes

- Another program holds Space or Esc as a hotkey: the look says so in the log and does not open.
- Space on a file whose box can be ticked also ticks it: the dock does not hold the key back.
- A file that cannot be read, or is damaged, shows as an icon.
- A film without a codec shows as an icon.
- A film takes memory for the pictures decoded ahead: 1.6 GB for one of 4500 x 3000, given back as the
  look ends.

## Threat model

- The file is hostile. It reaches only Windows' decoders, in the process that ends with the look.
  Sizes are bounded before anything is decoded. Text is drawn as text; nothing in it is followed.
- The path is never logged and is not on the command line: the process asks Explorer itself.
- A PDF is drawn as a picture. Links, scripts and forms in it do nothing.
