# 0025: A card for Bluetooth devices that connect and disconnect

Status: accepted

## Context

Windows says nothing, or shows a small notification, when earphones or a mouse connect. Whether they
did, and how much charge they have, is several clicks away.

## Decision

"Bluetooth connection card" in Dock settings, off by default. When a paired device connects, a card in
the middle of the dock's monitor shows its picture, its name and its charge for a few seconds. It
takes no input and never the focus. AirPods have a picture of their own: the case opens and the
earphones rise out of it. When a device disconnects, a card shows the same in reverse, with the word
"Disconnected" and no charge. A mouse has a picture too, and other devices a sign. All pictures are
drawn by the dock; none is Apple's.

### Hearing of a connection

- The Bluetooth adapter's driver tells of every connection (`GUID_BLUETOOTH_HCI_EVENT` in
  `WM_DEVICECHANGE`, `platform::bluetooth`). Nothing is asked repeatedly, so the dock stays idle. The
  adapter is opened without any access rights and closed when it is about to be removed.
- The driver also tells of attempts that fail and of devices that are not the user's. So a thread
  looks the address up among the paired devices, for up to six seconds, and shows a card only once
  Windows says the device is connected.
- What it is comes from its class, or for Low Energy devices from the appearance Windows keeps in the
  registry of its Bluetooth driver. Without either the card shows the Bluetooth sign.
- A mouse or a keyboard that was away for less than half an hour only slept, and any device that was
  away for less than 1.2 seconds only lost its connection: no card, neither for leaving nor for coming
  back. A mouse or a keyboard that leaves gets none at all. None is shown over a full-screen
  program.

### Charge

- For most devices Windows knows it. It is what the device last said, so the dock looks again for
  some seconds.
- For AirPods Windows does not. They send it to everyone nearby in an advertisement without
  encryption, in steps of ten percent. For eight seconds after they connect the dock listens for it
  with Windows' own advertisement watcher, which only receives. Of messages with the right product
  number it takes the strongest, and none that is weaker than -72 dBm.
- What is not known is not shown. AirPods round down, so a zero is shown as "<10%". The case tells its
  charge only while an earphone is in it.

## Rejected

- Asking Windows for the list of connected devices every few seconds: a poll that never ends.
- `DeviceWatcher` of Windows.Devices.Enumeration: it goes through every paired device at start, keeps
  threads and several megabytes, and reports changes that are not connections.
- Listening for advertisements all the time, to show the card when the case is opened: it costs power,
  and other people's AirPods would show too.
- Connecting to AirPods as Apple's devices do, for exact numbers: a protocol that needs a driver.
- Apple's pictures and films: they are Apple's.

## Failure modes

- No adapter, or Bluetooth is off: nothing is heard. An adapter that comes later is noticed.
- AirPods are not heard in time: the card says "Connected" without a charge.
- Somebody else's AirPods of the same model are closer than the user's own: the card may show their
  charge. The message does not say whose it is.
- An attempt to connect that fails ends with the same message as a connection. A device that was not
  seen to connect after an attempt is not shown as one that left.
- A device that goes out of range and back shows both cards.
- Several devices connect at once: their cards follow each other, four at most.

## Threat model

- Advertisements come from anyone nearby. They are read as bytes with every length checked, and only
  three numbers up to 100 come out of them. They cause nothing but those numbers on a card that shows
  anyway.
- A device's name is text it chose itself. It is drawn on one line, cut to the card's width, and
  never logged; neither are addresses.
- The dock sends nothing, pairs with nothing and changes no Bluetooth setting.
