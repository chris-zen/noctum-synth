# Selkie Patches

A patch holds the sound, the [patterns](../../features/sequencer.md) and, on the
desktop, all layers with their zones.

64 factory patches come with it, in the folders Arp, Bass, FX, Keys, Lead, Mallet,
Pad, Pluck and Wind. Each has a sequence. For most, press Play and hold a key to
move it to another pitch; the arpeggios run while you hold keys, and Tap Steps plays
one step for each key.

On the desktop, the factory patches are read-only: tick **Edit factory patches** in **Settings** > **General** to change them.
Each is written once: one that you change, rename or remove is not written again. To get it
back as it came, remove its file and its line in `installed` of `library.json`.

| Where | Patches |
| --- | --- |
| Desktop | Files in the library, in the `selkie/` folder of the [config folder](../../apps/desktop.md#where-files-are-kept) |
| Mini | Bank 1 is the factory's, bank 2 has 128 slots of yours |
| Micro | The factory patches and 128 slots, if the firmware is built to [store them](../../../developers/platforms/daisy.html#selkie) |

The Mini and the Micro play one layer.

Older versions of the app cannot open a patch that has patterns or several layers.
