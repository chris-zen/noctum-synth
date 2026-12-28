# noctum-analysis

Host-only audio analysis, shared by the desktop apps and the tools. It knows
nothing about a user interface, a protocol or an instrument: samples go in,
typed values come out.

| Module | Contents |
| --- | --- |
| `audio` | Sample buffers and their levels |
| `load` | Reading part of a recording (WAV so far) |
| `time` | Player-style times such as `1:23` |
| `resample` | Offline sample-rate conversion |
| `spectrum` | Windows and spectra |
| `stft` | Short-time transform and its inverse |
| `separate` | Pulling one part out of a mix (experimental, see below) |
| `stats` | Small statistics |
| `pitch` | Pitch over time |
| `onset` | Level over time and where notes begin |
| `transcribe` | The notes of a single line |
| `tempo` | Tempo from note starts |
| `features` | Envelope, pitch, harmonics and timbre of each note |
| `compare` | Distances, score and named differences between two sounds |
| `preview` | Whole-file measurements of a short render |
| `image` | Spectrogram pictures |

```bash
cargo test --quiet -p noctum-analysis
```

## Separation is experimental

The signal-processing separator in `separate` was not good enough on real
tracks. Nothing in the apps uses it; sound matching expects audio in which the
sound already plays alone. A proper stem separator is a later piece of work,
behind the `Separator` trait.
