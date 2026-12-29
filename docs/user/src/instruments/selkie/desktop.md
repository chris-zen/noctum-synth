# Selkie on the Desktop

Choose Selkie at the left end of the top bar. What the app has for every
instrument is in [The Desktop App](../../apps/desktop.md). Selkie has no analysis
views of its own.

## Sound

The page goes the way the sound does, and everything is always on it.

| Module | Has |
| --- | --- |
| Sequencer bar | BPM, **Arp Div** (the step of the arpeggiator, which a synced LFO counts in), pattern, Play and Record |
| Exciter, Resonator | The engine, chosen at the top right, its four knobs, and below them the [settings of that engine](engines.md#settings-of-each-engine) |
| LFO, Envelope | Two of each. With Clk Sync, an LFO's Freq steps through lengths |
| Modulation Matrix | The eight routes: source, destination, amount |
| Arpeggiator | On, Range, mode, Hold, Repeats, Relatch |
| Effects | Delay and reverb |
| Play | Glide, Damper, Legato, Mono or Poly, Unison, Detune, Spread |

Double-click a knob to reset it, or click its value and type it with a unit:
`250 ms`, `2 s`, `5 Hz`, `3 kHz`.

## Layers

The **Layers** bar sets 1, 2 or 4 layers. Each layer is a whole sound with its own
patterns, arpeggiator, delay and reverb, and the 16 voices are shared equally. For
each layer you set the keys that play it, its MIDI channel, level, pan and
transpose. The same keys stack layers, different key ranges split the keyboard,
and different channels make each a part of its own.

Click **Layer N** to edit it. **Sound…** gives it the sound of a saved patch.
Tempo, pedal and wheels are shared, and changing the number of layers stops what
sounds.

## Controllers

Right-click a knob and choose **MIDI Learn** to give it a controller of yours. The
same menu forgets or resets it, and **Reset MIDI map** in Settings restores the
[defaults](midi.md).
