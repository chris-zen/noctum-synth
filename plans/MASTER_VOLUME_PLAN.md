# Master volume on the Noctum Micro and Mini

## What exists

| Piece | State |
| --- | --- |
| Engine | `ControlMessage::SetMasterVolume`, 0 to 1 linear gain, smoothed about 5 ms, after the limiter; kept across program changes; not stored in the patch. |
| MIDI in | CC 7 and CC 37 set it, on both firmwares (`midi_control.rs` on Daisy, `midi.rs` on the Mini). Daisy is omni; the Mini follows its MIDI channel setting. |
| MIDI out | `ControllerEncoder::master_volume` sends CC 7 (used by the desktop app). |
| Hardware knob | Micro and Mini carriers have an analog dual 10k log pot for **headphones only**. No firmware reads it. |

Remote control over MIDI therefore works today. The gaps:

1. The curve is linear in amplitude (CC 64 is only -6 dB), so most of the travel does little.
2. Nothing on either screen shows or changes it, and the line outputs have no other control.
3. It returns to 100 % at every start.

## Proposed work

### Phase 1: audio taper over MIDI

- In the Rev2 MIDI layer only, map CC 7/37 to gain `(v/127)^2` (the General MIDI
  curve: 127 = 0 dB, 64 = -11.9 dB, 0 = silence), and make
  `ControllerEncoder::master_volume` send the square root so values round-trip.
- The engine stays linear.
- Update `synth-prophet/src/rev2/midi/tests.rs`, `midi-spec.md` and `parameters.md`.
- Also changes how the desktop app answers an external CC 7.

### Phase 2: show and set it on the panel

- `UiStatus` (`synth-prophet-rev2-panel/src/ui/status.rs`) records the last
  `SetMasterVolume` it observes, so a MIDI change shows on screen. It must not mark
  the program as edited (it does not today).
- Add a "Master" knob, in dB, to the MISC tab of the shared panel UI
  (`synth-prophet-rev2-panel/src/ui`), so the Micro and the Mini both have it. Not in
  the Settings view: that is behind the `settings` feature, which the Micro has off.
  It applies as you turn.
- The panel sends the same `SetMasterVolume`, so panel and MIDI share one value and
  the last writer wins.

### Phase 3: remember it (Mini)

- `master_volume=` in `/data/config/noctum-settings` (`settings/store.rs`), applied at start.
- Write only once the value has been still for a second or so: a CC sweep must not
  write to the SD card on every step.

## Checks

- Host tests: taper round-trip, status records without marking edited, settings
  parse and save, out-of-range value ignored.
- `test-matrix` for the instrument crate, Daisy firmware build.
- On the Mini: send CC 7 = 127, 64, 0; measure the line output; confirm no zipper
  noise on a fast sweep; restart and confirm the level.

## Behaviour to know

- Master volume also lowers the USB audio signal (the Daisy pushes the finished block
  to USB), so it affects recording levels.
- The headphone pot comes after it: the two multiply.

## Progress

All three phases are written and pass host tests; none has run on a board. The level
is saved by the screen's thread, so a Mini without a screen restores it but never saves
it. -24 dB and below counts as very low.

## Decisions

1. CC 7/37 use the audio taper.
2. Both the Micro and the Mini show and set the level, from the shared panel UI.
3. Only the Mini remembers it for now. A very low stored level shows on the main
   screen, so it does not look like a fault.

Out of scope: reading the headphone pot in firmware (needs an ADC and a board change).
