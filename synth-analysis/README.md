# synth-analysis

Host-only audio analysis, shared by the desktop apps and the tools. It knows
nothing about a user interface, a protocol or an instrument: samples go in,
typed values come out.

| Module | Contents |
| --- | --- |
| `audio` | Levels of sample buffers |
| `spectrum` | Windows and spectra |
| `preview` | Whole-file measurements of a short render |
| `image` | Spectrogram pictures |

```bash
cargo test --quiet -p synth-analysis
```
