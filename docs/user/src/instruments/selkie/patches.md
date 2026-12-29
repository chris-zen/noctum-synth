# Selkie Patches

A patch holds the sound, the [patterns](../../features/sequencer.md) and, on the
desktop, all layers with their zones.

33 factory patches come with it, in the folders Bass, Lead, Wind, Keys, Pluck,
Mallet, Pad and Arp. Each has a sequence: press Play and hold a key to move it to
another pitch.

| Where | Patches |
| --- | --- |
| Desktop | Files in the library, in the `selkie/` folder of the [config folder](../../apps/desktop.md#where-files-are-kept). The `Factory` folder is read-only |
| Mini | Bank 1 is the factory's, bank 2 has 128 slots of yours |
| Micro | The factory patches and 128 slots, if the firmware is built to [store them](../../../developers/platforms/daisy.html#selkie) |

The Mini and the Micro play one layer.

Older versions of the app cannot open a patch that has patterns or several layers.
