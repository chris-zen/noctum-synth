# The Front Panel

The Micro and the Mini share one front panel: a 320x240 screen and five encoders.
Four **value encoders** sit under the screen's columns and change what is above
them. The **control encoder** moves around. Each encoder can be pushed.

<div class="screens">
<figure><img src="../screens/selkie-menu.png" alt="The view menu"><figcaption>The view menu</figcaption></figure>
</div>

## Status bar

| Shows | Meaning |
| --- | --- |
| Name | The model or instrument, and the edited layer |
| Meters | Left and right output level, 3 dB a segment. A turned-down master volume shows in their place |
| `CPU` | The load of the worst block of the last half second: yellow from 80 %, red from 95 % |
| `AUDIO` | Green while a computer records the USB audio |
| `MIDI` | Green once USB MIDI is set up, yellow on messages |
| Voices | Sounding voices out of all |

## Getting around

| Do | To |
| --- | --- |
| Hold the control encoder | Open the view menu; turn to choose, push to open |
| Turn the control encoder | Move through tabs, rows or the list of patches |
| Push and turn it | Jump between groups of tabs |
| Push it in Patches | Load the patch under the cursor |

## Changing values

- A value encoder changes what is above it.
- A push flips the switch above it, on release, if it was not turned meanwhile.
- Spinning it moves a wide range faster. Pushed and turned, it moves one step a
  click, and a tenth of one on frequencies and envelope times.

## Shortcuts

Holding the control encoder's push acts as Shift for the value encoders.

| Gesture | Does |
| --- | --- |
| Shift + value encoder 1 turn | Edit layer A (left) or B (right) |
| Shift + value push 1, 2, 3, 4 | Go to Patches, Parameters, Mod Matrix, Sequencer |

What each tab holds is in [Hesper on the Panel](../instruments/hesper/panel.md)
and [Selkie on the Panel](../instruments/selkie/panel.md).

## Without encoders

On the Mini a MIDI controller can stand in for them. It is on by default and can
be turned off, or moved to its own port or channel, on the Remote tab of
Settings.

| CC | Control | Value |
| --- | --- | --- |
| 40 | Control encoder turn | relative |
| 41 to 44 | Value encoder 1 to 4 turn | relative |
| 45 | Control encoder push | 127 down, 0 up |
| 46 to 49 | Value encoder 1 to 4 push | 127 down, 0 up |
| 50 | Sequencer start and stop | 127 toggles |
| 51 | Shift | 127 down, 0 up |

With this Shift, unlike the held encoder, Shift and a control click edits the
other layer.

Relative values are two's complement: 1 is one click clockwise, 127 one
anticlockwise. These controllers then never reach the instrument.
