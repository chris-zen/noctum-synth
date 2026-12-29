# Making sounds on Selkie

Choose the exciter and the resonator first: they decide what kind of thing sounds. Then the
macros, then the play settings, then movement, then delay and reverb. The rules behind this are in
synth://guide/semantics.

## Start from a factory patch

new_buffer takes the path of a patch. These show what the engines do together:

| Sound | Patch | What makes it |
| --- | --- | --- |
| Bass | `Factory/Bass/008-BASS-Round Bass` | Saw into String, short, not too bright |
| Bass | `Factory/Bass/009-BASS-Rubber Bass` | FM into Filter, the envelopes on the colour and the brightness |
| Lead | `Factory/Lead/017-LEAD-Glide Lead` | Saw that lasts into Filter, legato with glide, a light vibrato |
| Wind | `Factory/Wind/037-WIND-Breath Flute` | Noise that lasts into Tube |
| Organ | `Factory/Keys/011-KEYS-Drift Organ` | Additive that lasts into Comb, two LFOs |
| Keys | `Factory/Keys/015-KEYS-Stiff Piano` | Additive into a String that is a little stiff |
| Pluck | `Factory/Pluck/035-PLUCK-Nylon Run` | a short Noise into String |
| Bar | `Factory/Mallet/024-MALLET-Marimba Phase` | Mallet into Modal, `resonator_structure` at a third |
| Bell | `Factory/Mallet/027-MALLET-Temple Bell` | Mallet into Modal near a plate, hardly damped |
| Pad | `Factory/Pad/029-PAD-Bowed Glass` | Wavetable that lasts into Modal, the envelope on the level |
| Arpeggio | `Factory/Arp/004-ARP-String Run` | two octaves up in sixteenths, a dotted echo |

## Which control does what one hears

- Short or lasting: `exciter_contour`. Below 0.2 it is struck or plucked, and the resonator rings by
  `resonator_damping`. Near 1 it is bowed or blown for as long as the key is held.
- Dark or bright: `exciter_colour` for the attack and for a sound that lasts, and
  `resonator_brightness` for the ring after it.
- In tune or metallic: `resonator_structure` with String and Modal, `exciter_shape` with FM and
  Additive.
- After the key: `play_damper` low lets it ring on, high chokes it.
- A slow attack: a route from the Envelope to the Level with an amount near 1, and `env_attack` up.
- Vibrato: a route from the LFO to the Pitch with an amount of about 0.2.
- An accent: a route from Velocity to the Colour. A louder key is brighter even without one.
- Space: `reverb_mix`, the only part that is stereo.

## Chords and width

- `play_mode` Poly for pads, keys and bells; Mono for basses and leads, where `play_legato` and
  `play_glide` phrase the line. A long ring (`play_damper` low) eats voices in Poly.
- Thick: `unison_voices` 2 to 4 with `unison_detune` 0.1 to 0.3. In Poly it divides the notes.
- Wide: `voice_spread` 0.3 to 0.7. It sets apart the voices of a chord or of a unison stack; a
  single Mono voice stays in the middle.

## Arpeggios

Use set_arpeggiator with the mode, the octaves, the tempo and the step. Hold a chord in
render_preview for some seconds and read the onsets. `play_damper` high keeps fast steps apart.

## Patterns

set_sequence writes a line of your own, one note a step, at `bpm` and `clock_divide`.
set_gated_sequence adds tracks that move parameters with it, such as a `resonator_damping`
that opens every fourth step. Hear them with use_sequencer in render_preview, and start
them on the live synth with sequencer_transport. A pattern is saved with the patch.

## Reading a render

- A plucked sound that decays has no sustain: compare the decay instead.
- The synth plays one note at a time. A chord without the arpeggiator is its last key.
- A sound with stiff partials gives an unsure pitch. Read the strongest partials.
- The output is limited softly, which a render does not report. If the peak is near 0 dB, lower
  `resonator_level`.
