# Drum recipes for Talos

Set the model, then its knobs. N is the number of the voice. Values are places to start.

## One drum

- Deep kick: `Kick`, `voice_N_tune` 0.2, `voice_N_decay` 0.7, `voice_N_shape` 0.1, a
  little Click. For a hard one raise `voice_N_shape` and Punch, and shorten
  `voice_N_decay`.
- Snare that cuts: `Snare`, `voice_N_shape` 0.6 for more wires than skin, Snap up,
  `voice_N_color` 0.6. For an acoustic one take `Wires` with Tightness above 0.6.
- Hats: two voices of `Hat` with the same knobs, one with `voice_N_decay` near 0.2 and one
  near 0.7, both with `voice_N_choke` 1.
- Hand drum: `Skin`, `voice_N_shape` low for the centre and high for the edge, Mallet high
  for fingers and low for a soft beater. Bend makes hard hits fall in pitch.
- Cymbal or gong: `Plate`, `voice_N_decay` high, Bloom up so that it opens after the hit.
  It is loud when many hits add up, so keep `voice_N_level` low.
- Marimba, block, glass: `Bar`, with `voice_N_shape` 0 wood, 0.5 metal, 1 glass.
- Shaker: `Grains` with a short `voice_N_decay`, `voice_N_color` high.
- Water: `Drops` for drips to a splash, `Bubbles` for one to a boil. Both like some
  `voice_N_reverb`.

## A kit

1. Kick and snare first, then hats, then one or two voices with a character of their own.
2. Balance with `voice_N_level`: a hat needs about a quarter of what a kick does.
3. Leave the kick and the snare near the middle, and spread the others with `voice_N_pan`.
4. Send little to the effects: `voice_N_reverb` 0.1 to 0.3 on snares and skins, none on the
   kick. `voice_N_delay` suits one sparse voice.
5. `drive` 0.1 to 0.3 glues the kit; more is an effect.

## A pattern

- Vary velocities: ghost notes at 30 to 60, accents at 110 to 127.
- Move something slowly with set_gated_sequence, such as `voice_N_decay` of a hat.

`Factory/Club`, `Factory/Skins`, `Factory/Water` and `Factory/Temple` show how far kits can
be from each other: load one and read it with get_patch and get_sequence.
