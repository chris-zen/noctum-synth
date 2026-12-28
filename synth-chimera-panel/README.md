# synth-chimera-panel

Chimera's front panel UI for a 320x240 screen, `#![no_std]`, built on
[`synth-panel`](../synth-panel). No hardware: a project feeds it inputs, carries
out what it asks through `Host`, and draws the frames it gives.

## Screens

- **Parameters**: EXCITER, RESONATOR, PLAY, ENV, LFO, ENV 2, LFO 2, ARP, CLOCK, DELAY, REVERB,
  MISC. The first two show the model's name and picture. Their Model key (or a
  click of the control encoder, or shift with the first value encoder) chooses the
  model, and More gives the knobs of the chosen one. A thin arc outside a knob
  shows how far the routes of the mod matrix move it.
- **Mod Matrix**: eight routes; the first three encoders change source,
  destination and amount, the fourth push clears the route.
- **Patches**: the factory patches, read-only, and 128 slots of the user's. Its
  fourth key starts and stops the sequencer, and the status bar shows whether it
  runs.

Every parameter of the engine can be reached; a test checks it.

## Using it

`Panel` takes `Input`s. The audio task reports what it sends to the engine to a
`Feed`, which copies the patch into a `PatchMirror`; `Panel::sync` reads it. The
host answers `Panel::missing_name` also for empty slots, with "Empty". Offer
Save and Init with `Panel::with_program_actions`, and MIDI Ch with
`Panel::set_midi_channel`.

The Daisy firmware of Chimera is such a host:
[`ui/display/chimera.rs`](../hardware/daisy/firmware/src/ui/display/chimera.rs).

The `standalone` feature (default) picks a lane width and a filter for
`synth-core`; a firmware turns it off.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-chimera-panel
```

`tests/golden.rs` draws every screen, whole and in bands of 20 rows, writes them
as PNG with contact sheets to `target/chimera-screens/`, and compares a hash of
each with `tests/golden/screens.txt`. After a change that is meant to be seen,
look at the pictures, then record the hashes again with `UPDATE_GOLDEN=1`.
