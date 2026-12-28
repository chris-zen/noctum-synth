# What the parameters of Chimera do

Signal flow: exciter, then resonator, then delay, then reverb, then output. play_mode
is Mono, where the last key sounds, or Poly, a note for each key, up to 16 voices.
play_glide, play_legato and play_damper set how the keys play. unison_voices stacks
voices on each note, detuned by unison_detune (0.2 is 10 cents); in Poly a stack of 2
leaves 8 notes, of 4 leaves 4. voice_spread places the voices between left and right.
Poly plays 6 dB softer a voice than Mono, to leave room for chords.

There are 1, 2 or 4 layers, each a whole sound with patterns and effects of its own, that
share the 16 voices equally. set_layer_setup sets layers, and in zones the keys (low,
high), MIDI channel (0 is all), level, pan and transpose of each, and with patch gives one a
saved sound. Same keys stack the layers, different ranges split the keyboard. The layer
argument of the other tools is "1" to "4". bpm is one for all, and save_patch saves them
all. With several, play_note reaches every layer whose keys have the note.

The arpeggiator, a synced LFO and a synced delay share one clock: the tempo is bpm, and
clock_divide is the length of a step. With arp_enabled the held keys play one after
another, a step each; arp_hold keeps them playing after release. With lfo_clock_sync on,
a cycle of the LFO lasts lfo_sync_division, in those steps, in place of lfo_rate; turn
lfo_retrigger off to let a cycle span several notes. delay_mix and reverb_mix are 0 when
an effect is off. delay_sync makes the echo a note value at bpm, whatever clock_divide
is; delay_time applies when it is Off. The reverb is stereo. play_note holds its notes
for duration_ms, so an arpeggio is heard for that long. When the app follows MIDI clock,
that tempo replaces bpm on the live synth; render_preview always uses bpm, and give it a
duration_s to hear more of a long tail.

A patch has patterns, and the selected one plays when the sequencer runs. set_sequence
writes its notes: one a step, a tie or a rest. set_gated_sequence has up
to 4 tracks beside them. The destination is a key from track_destinations, or Off. A step is
0 to 125, or "rest" to keep the value before it. It adds to the knob, 125 as much as the
knob's whole range, so set the knob low to hear it move. There are no modes. The steps last
clock_divide as it was when the tool wrote them; changing that later moves only the
arpeggiator. Both kinds start and stop together. get_sequence shows the selected pattern,
and says so if the user drew notes that these tools cannot show.

Modulation is 8 routes, mod1 to mod8, each a source (Off, LFO, Envelope, LFO 2,
Envelope 2, Velocity, Mod Wheel, Aftertouch), a destination (Colour, Shape, Contour, Structure, Brightness,
Damping, Pitch, Level) and an amount from -1 to 1, which adds to the knob. For the pitch
the amount is 24 semitones times its cube: 0.2 is a vibrato, 0.35 a semitone, 0.79 an
octave. For the level it is a depth below resonator_level: above 0 the source opens the
level from 1 minus the amount up to full (an envelope swell), below 0 it turns it down.
lfo_rate, lfo_wave, lfo_retrigger, lfo_clock_sync and lfo_sync_division set the LFO,
env_attack, env_decay, env_sustain and env_release the envelope; the lfo2_ and env2_ ones
set the second of each. All do nothing without a route from them. Velocity already makes a key louder and brighter without a route. To
hear a route from the wheel or the aftertouch, give render_preview mod_wheel or
aftertouch.

Each module has an engine, three macros from 0 to 1 and a level. What a macro does
depends on the engine; see each description.

exciter_contour near 0 is a pluck or a strike; near 1 it sustains while the key is held,
like bow or breath.

exciter_engine Mallet is a blow on a Hertzian contact: Colour its hardness, Shape from
rough to smooth, Contour from one blow over bounces to a roll while the key is held. FM
is two sine operators: Colour the index, Shape the ratio (0 clangs, 1 is 1:1).
Wavetable: Shape morphs from glass over two vowels, a narrow pulse, an organ, a near
sine and a square to a saw. Additive: Shape from stretched, bell-like partials to
harmonic ones at 1.

resonator_engine Dry passes the exciter through, which shows what the exciter alone
does. Filter is two resonant lowpasses that ring: one at the note, one that Structure
moves over the harmonics. Comb is two feedback delays: one at the note, and one that
Structure takes from unison over a beating pair, a minor third and a fifth to the
octave. Tube is a wind instrument's bore: with Noise and Contour near 1 a reed sounds it
while the key is held, and more Damping leaves only breath; the other exciters ring it.
Structure takes it from a widening bore, the fullest, over a straight one (odd partials,
as a clarinet) to a narrowing, hollow one.

Each engine also has settings of its own, named after it (saw_, noise_, mallet_, fm_,
wavetable_, additive_; string_, modal_, filter_, comb_, tube_). They do nothing while
another engine is chosen, a patch keeps them all, and their defaults leave the macros as
described above. Exciters: saw_scrape adds bow noise and saw_width a second edge, thin
and hollow; noise_density goes from grains to a wash; mallet_weight makes the head light
or heavy; fm_fine detunes the modulator for beats and fm_feedback makes it brighter,
towards a buzz; wavetable_bank swaps the waves that Shape goes over (Sweep a moving
formant, Sparse few high partials) and wavetable_detune adds a second copy;
additive_partials is how many, additive_odd_even their balance. Resonators:
string_strike and modal_strike move where it is hit, string_pickup and modal_pickup
where it is heard; filter_mode is Low, Band or High and filter_drive its distortion;
comb_polarity Negative is hollow, with odd partials only, and comb_tuning moves the
second comb from Structure's interval by 12 semitones times its cube (0.63 is 3
semitones); tube_breath is the air in the tone and tube_reed the stiffness, for a tube
that Noise blows.

render_preview renders offline at full volume (the app's volume knob does not apply) and
does not sound through the speakers.
