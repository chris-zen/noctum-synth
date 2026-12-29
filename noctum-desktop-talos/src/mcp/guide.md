# What the parameters of Talos do

Signal flow: 8 voices, each with its drive, level and pan, are mixed; the mix goes through
`drive`, and `level` sets how loud the kit is. Each voice also sends to one delay and one
reverb with `voice_N_delay` and `voice_N_reverb`, 0 for none. The sends follow the level of
the voice, and `drive` does not touch the effects.

Every voice is equal: any voice can play any model, also several the same one. A voice is
hit by the MIDI note in `voice_N_note`, from 16 up; voices with the same note play
together. Notes 0 to 15 are not drums: on the MIDI input they select patterns 1 to 16.
Drums end by themselves, so the length of a note means nothing.

`voice_N_model` keeps Tune, Decay, Color and Shape when it changes, and puts the two knobs
of the model's own back to its defaults. So set the model first, and then its knobs; in
one set_params both are right. A model's `voice_N_own_1` and `voice_N_own_2` have the names
listed in models, where its factory sounds are too: start from one of them.

Four knobs mean the same in every model. `voice_N_tune` is pitch or size,
`voice_N_decay` the time it rings, `voice_N_color` dark to bright, and `voice_N_shape` the
character: read its description for each model. A soft hit is quieter and darker.

Analog models (`Kick`, `Snare`, `Clap`, `Hat`, `Tom`, `Bell`) are oscillators and noise
under envelopes. Modal ones (`Skin`, `Wires`, `Bar`, `Plate`) are bodies that ring when they
are struck; hitting one that still rings adds to it. Particle ones (`Drops`, `Bubbles`,
`Grains`) are clouds of small sounds, different at each hit.

`voice_N_choke` puts voices in a group from 1 to 4: a hit cuts off the others of its
group, as a closed hat does an open one. `voice_N_mute` takes no hits.

`delay_sync` makes the echo a note value at `bpm`; `delay_time` applies when it is Off.

A program has patterns, and the selected one plays when the sequencer runs. set_sequence
writes hits: each step has the notes of the voices to hit, any number of the 8, with a
velocity each, or none for a rest. There are no ties. A step is a 1/16 unless clock_divide
says otherwise. It replaces the hits of the selected pattern. set_gated_sequence has up to
4 tracks beside them that move a parameter: the destination is a key from
track_destinations, or Off. A step is 0 to 125, or "rest" to keep the value before it. It
adds to the knob, 125 as much as the knob's whole range. There are no modes. get_sequence
shows the selected pattern, and says so if the user made something that these tools cannot
show; set_sequence then makes a new pattern.

render_preview renders offline at full volume (the app's volume knob does not apply) and
does not sound through the speakers. Give it the notes of the voices, or have it run the
sequencer, and a duration_s that leaves room for the effects to die away.
