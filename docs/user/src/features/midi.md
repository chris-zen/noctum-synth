# MIDI and Clock

What each message does to a sound is listed per instrument:
[Hesper](../instruments/hesper/midi-spec.md),
[Selkie](../instruments/selkie/midi.md) and [Talos](../instruments/talos/midi.md).

## Connecting

| Where | How |
| --- | --- |
| Desktop | Choose inputs and an output in [Settings](../apps/desktop.md#settings), each input with its channel |
| Micro | USB MIDI, on all channels |
| Mini | USB or a MIDI port, chosen with its channel on the MIDI tab of Settings |

## Programs

Bank Select (CC 0 or CC 32) and then Program Change load a stored program.

## Clock

The arpeggiator, the sequencer and synced LFOs and delays run at one tempo: the
patch's BPM, or that of an incoming MIDI clock.

| Mode | Does |
| --- | --- |
| Off | The patch's BPM |
| Slave | Follows the clock, and Start and Stop |
| Slave No S/S | Follows the clock, ignores Start and Stop |
| Master | Sends the clock (desktop) |

Set it in Settings on the desktop, on the MISC tab of the panel for Selkie, or
with NRPN 4099 for Hesper.

## Using the desktop with a hardware synth

The app can drive a synth on its MIDI output: it sends what you change and what
you play, and **Forward** passes an input through. See
[Settings](../apps/desktop.md#settings).
