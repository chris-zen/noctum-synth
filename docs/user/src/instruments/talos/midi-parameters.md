# Talos MIDI Parameters

Every parameter of a kit has an NRPN number, and some have a controller too.
[MIDI](midi.md) says how to send both.

## Voices

The number is that of voice 1. Add 128 for each voice after it, up to 896 for
voice 8. The controllers are those of voices 1 to 8 in order.

| NRPN | Parameter | CC | Values |
| --- | --- | --- | --- |
| 0 | `model` |  | index of the model |
| 1 | `tune` | 12–19 | amount |
| 2 | `decay` | 20–27 | amount |
| 3 | `color` | 80–87 | amount |
| 4 | `shape` |  | amount |
| 5 | `own_1` |  | amount |
| 6 | `own_2` |  | amount |
| 7 | `level` | 70–77 | amount |
| 8 | `pan` |  | −1 to 1 |
| 9 | `drive` |  | amount |
| 10 | `choke` |  | 0 off, 1–4 |
| 11 | `note` |  | 16–127 |
| 12 | `mute` |  | off, on |
| 13 | `delay` |  | amount |
| 14 | `reverb` |  | amount |

## Kit

| NRPN | Parameter | CC | Values |
| --- | --- | --- | --- |
| 1024 | `bpm` |  | 30–250 BPM |
| 1025 | `drive` | 88 | amount |
| 1026 | `level` |  | amount |
| 1027 | `delay_time` | 89 | amount |
| 1028 | `delay_sync` |  | index of the division |
| 1029 | `delay_feedback` | 90 | amount |
| 1030 | `delay_tone` |  | amount |
| 1031 | `reverb_decay` | 91 | amount |
| 1032 | `reverb_tone` |  | amount |
