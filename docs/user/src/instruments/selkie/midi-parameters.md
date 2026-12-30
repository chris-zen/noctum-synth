# Selkie MIDI Parameters

Every parameter of a patch has an NRPN number, and some have a controller too.
[MIDI](midi.md) says how to send both.

The number below is that of the first timbre. Add 1024 for the second, 2048 for
the third and 3072 for the fourth. The names are those of the
[preset format](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/tests/golden/params-v1.txt).

| NRPN | Parameter | CC | Values |
| --- | --- | --- | --- |
| 0 | `exciter_engine` | 12 | 0 Saw, 1 Noise, 2 Mallet, 3 FM, 4 Wavetable, 5 Additive |
| 1 | `exciter_colour` | 70 | amount |
| 2 | `exciter_shape` | 71 | amount |
| 3 | `exciter_contour` | 72 | amount |
| 4 | `exciter_level` | 73 | amount |
| 5 | `resonator_engine` | 13 | 0 Dry, 1 String, 2 Modal, 3 Filter, 4 Comb, 5 Tube |
| 6 | `resonator_structure` | 74 | amount |
| 7 | `resonator_brightness` | 75 | amount |
| 8 | `resonator_damping` | 76 | amount |
| 9 | `resonator_level` | 77 | amount |
| 10 | `play_glide` | 78 | amount |
| 11 | `play_legato` | 68 | off, on |
| 12 | `play_damper` | 79 | amount |
| 13 | `lfo_rate` | 14 | amount |
| 14 | `lfo_wave` | 15 | 0 Triangle, 1 Saw, 2 Reverse Saw, 3 Square, 4 Random |
| 15 | `lfo_retrigger` |  | off, on |
| 16 | `env_attack` | 16 | amount |
| 17 | `env_decay` | 17 | amount |
| 18 | `env_sustain` | 18 | amount |
| 19 | `env_release` | 19 | amount |
| 20 | `arp_enabled` |  | off, on |
| 21 | `arp_mode` |  | 0 Up, 1 Down, 2 Up-Down, 3 Assign, 4 Random |
| 22 | `arp_range` |  | 0 1 Oct, 1 2 Oct, 2 3 Oct |
| 23 | `arp_repeats` |  | 0 1x, 1 2x, 2 3x |
| 24 | `arp_relatch` |  | off, on |
| 25 | `arp_hold` |  | off, on |
| 26 | `bpm` |  | 30–250 BPM |
| 27 | `clock_divide` |  | 0–12 |
| 28 | `delay_mix` | 20 | amount |
| 29 | `delay_time` | 21 | amount |
| 30 | `delay_sync` |  | 0–11 |
| 31 | `delay_feedback` | 22 | amount |
| 32 | `delay_tone` | 23 | amount |
| 33 | `reverb_mix` | 24 | amount |
| 34 | `reverb_decay` | 25 | amount |
| 35 | `reverb_tone` | 26 | amount |
| 36 | `mod1_source` |  | 0–7 |
| 37 | `mod1_destination` |  | 0–7 |
| 38 | `mod1_amount` | 80 | −1 to 1 |
| 39 | `mod2_source` |  | 0–7 |
| 40 | `mod2_destination` |  | 0–7 |
| 41 | `mod2_amount` | 81 | −1 to 1 |
| 42 | `mod3_source` |  | 0–7 |
| 43 | `mod3_destination` |  | 0–7 |
| 44 | `mod3_amount` | 82 | −1 to 1 |
| 45 | `mod4_source` |  | 0–7 |
| 46 | `mod4_destination` |  | 0–7 |
| 47 | `mod4_amount` | 83 | −1 to 1 |
| 48 | `mod5_source` |  | 0–7 |
| 49 | `mod5_destination` |  | 0–7 |
| 50 | `mod5_amount` | 84 | −1 to 1 |
| 51 | `mod6_source` |  | 0–7 |
| 52 | `mod6_destination` |  | 0–7 |
| 53 | `mod6_amount` | 85 | −1 to 1 |
| 54 | `mod7_source` |  | 0–7 |
| 55 | `mod7_destination` |  | 0–7 |
| 56 | `mod7_amount` | 86 | −1 to 1 |
| 57 | `mod8_source` |  | 0–7 |
| 58 | `mod8_destination` |  | 0–7 |
| 59 | `mod8_amount` | 87 | −1 to 1 |
| 60 | `lfo_clock_sync` |  | off, on |
| 61 | `lfo_sync_division` |  | 0–15 |
| 62 | `saw_scrape` |  | amount |
| 63 | `saw_width` |  | amount |
| 64 | `noise_density` |  | amount |
| 65 | `mallet_weight` |  | −1 to 1 |
| 66 | `fm_fine` |  | −1 to 1 |
| 67 | `fm_feedback` |  | amount |
| 68 | `wavetable_bank` |  | 0 Mixed, 1 Sweep, 2 Sparse |
| 69 | `wavetable_detune` |  | amount |
| 70 | `additive_partials` |  | amount |
| 71 | `additive_odd_even` |  | −1 to 1 |
| 72 | `string_strike` |  | −1 to 1 |
| 73 | `string_pickup` |  | amount |
| 74 | `modal_strike` |  | −1 to 1 |
| 75 | `modal_pickup` |  | amount |
| 76 | `filter_mode` |  | 0 Low, 1 Band, 2 High |
| 77 | `filter_drive` |  | amount |
| 78 | `comb_polarity` |  | 0 Positive, 1 Negative |
| 79 | `comb_tuning` |  | −1 to 1 |
| 80 | `tube_breath` |  | −1 to 1 |
| 81 | `tube_reed` |  | −1 to 1 |
| 82 | `lfo2_rate` |  | amount |
| 83 | `lfo2_wave` |  | 0 Triangle, 1 Saw, 2 Reverse Saw, 3 Square, 4 Random |
| 84 | `lfo2_retrigger` |  | off, on |
| 85 | `lfo2_clock_sync` |  | off, on |
| 86 | `lfo2_sync_division` |  | 0–15 |
| 87 | `env2_attack` |  | amount |
| 88 | `env2_decay` |  | amount |
| 89 | `env2_sustain` |  | amount |
| 90 | `env2_release` |  | amount |
| 91 | `lfo_enabled` |  | off, on |
| 92 | `lfo2_enabled` |  | off, on |
| 93 | `mod1_enabled` |  | off, on |
| 94 | `mod2_enabled` |  | off, on |
| 95 | `mod3_enabled` |  | off, on |
| 96 | `mod4_enabled` |  | off, on |
| 97 | `mod5_enabled` |  | off, on |
| 98 | `mod6_enabled` |  | off, on |
| 99 | `mod7_enabled` |  | off, on |
| 100 | `mod8_enabled` |  | off, on |
| 101 | `play_mode` |  | 0 Mono, 1 Poly |
| 102 | `unison_voices` |  | 0–15 |
| 103 | `unison_detune` |  | amount |
| 104 | `voice_spread` |  | amount |
