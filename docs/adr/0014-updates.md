# 0014: Updates

Status: accepted

## Context

A user of 0.1.0 learns of a new version only by looking at GitHub, and installing one closes the
dock: the taskbar comes back, windows move, and the dock starts anew. An update should take one
click and hardly be seen.

This is the first use of the network.

## Decision

### Checking

"Check for updates" in Dock settings is off until the user turns it on. While on, the dock asks
GitHub for the latest release of the repository a minute after it starts and then once a day:
one GET without an identifier or a version in it. HTTPS goes through WinHTTP and hashing and
signatures through CNG, both part of Windows, so there is no new dependency and no second
program.

A newer version puts a sign next to the clock. Its menu has Update now, What's new, Later (until
the next check) and Skip this version. Nothing is downloaded before a click.

"Install updates when idle", also off by default, is that click made by the dock: when nobody has
touched the PC for five minutes and no menu, launchpad or full-screen program is open. It is
looked at when the clock turns, so it adds no timer.

### Trust

The release has `<setup>.sig` next to the setup: the version, the setup's SHA-256 and an ECDSA
P-256 signature over the product, the version, the file name and the hash. The public key is in
the dock. The setup runs only when the signature verifies, the hash matches and the version is the
one offered and newer than the running one. The file is held open against writing from the check
until it has run.

`cargo xtask update-key FILE` makes the key pair once and refuses a file inside the repository;
`cargo xtask dist --key FILE` signs, and fails when the dock would refuse the signature. A build without a public key offers the download page
instead of installing.

### Putting the files in place

The setup, started with `--beside`, writes the files next to the installed ones and swaps them by
renaming, while the dock runs: Windows lets a running program be renamed, not replaced. The
program before stays as `litebrisk-dock.exe.old`. The new version's own setup does this, so a
release can add files the old one never heard of.

A dock that is not the installed copy (the zip) gets the download page.

### Changing over

1. The dock asks the supervisor for a successor. The supervisor starts `--dock --beside`, which is
   the new version, since it starts the file by its path.
2. The new dock draws its first picture in a hidden window, then asks the old one to yield: the
   old one lets go of tray icons, hooks and watches, stops answering the user and keeps its picture
   and the screen edge.
3. The new dock collects the tray icons, for a second at most, and shows itself over the old one.
4. It asks the old one to leave, which gives up the edge and exits with a code of its own (4),
   and takes the edge.

The taskbar stays hidden and its journal in place throughout. The supervisor stays the old program
until the next sign-in, so `--dock`, `--dock --beside`, the exit codes and the three requests are a
contract between versions.

Measured before the code: Explorer pushes a second strip on the same edge off the first one,
whatever it asks for, so the edge cannot be held by both. Between giving it up and taking it the
free area is larger for a moment and maximized windows are resized twice. In a live update the
edge was free for about 180 ms and a maximized window was still again after 450 ms; the dock and
the notification area stood on the screen in every frame, and the taskbar was in none.

### Going back

While `litebrisk-dock.exe.old` is there and the dock keeps failing (ADR 0003), the supervisor puts
it back, records the version as skipped and starts again, instead of giving up. It does the same
when a successor fails before it has taken over; the old dock then goes on. A supervisor deletes
the program before once the dock has run for a minute after a start of its own.

## Rejected

- Running the setup as a user would: it closes the dock and shows the taskbar in between.
- `ed25519` as in Litebrisk IDE: needs a crate.
- Trusting HTTPS and the GitHub account alone: a stolen token would reach every user.
- Restarting the supervisor too: its job ends the dock with it, so there would be a gap again.
- The supervisor holding the screen edge, which would avoid that: Explorer reports full-screen
  programs to the window that holds it, and the supervisor would have to pass that on.

## Failure modes

- No network, a timeout, a limit on requests: logged; the next check comes an hour later.
- The download fails or does not verify: nothing is kept, and the menu says so with a link to the
  page.
- The setup fails half way: it puts back what it swapped (ADR 0008).
- The new dock hangs before it yields or shows: the supervisor ends it after 15 seconds and goes
  back.
- The old dock has yielded and the new one dies or hangs: the old one exits after 5 seconds as if it
  had crashed; the supervisor ends the new one, goes back and starts a dock.
- The PC is turned off in the middle: the files are either all old or all new but for the moment
  of the renames, which the next setup repairs.

## Threat model

GitHub's answer is hostile until checked: size-capped, read for a tag and file names, and the
download addresses must be exactly those of this repository's release. Only a signed setup runs.
The key is a file on the owner's PC; whoever has it and the GitHub account can ship to every user,
and losing it ends updates in place, not the ones by hand.

Another program of the same user can send the three requests. That restarts the dock and nothing
more; such a program could already close it.
