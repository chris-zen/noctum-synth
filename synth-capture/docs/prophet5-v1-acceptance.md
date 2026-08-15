# Prophet-5 V acceptance (oscillator-static-v1)

Accepted software-model capture for plan 07. Full WAVs/NPZs live under the
durable project path (large artifacts stay local / gitignored as WAVs).

## Environment (adapter revision 7)

| Item | Value |
| --- | --- |
| Result | **pass** |
| Host OS | macOS 15 (darwin 24.6.0) |
| Plugin | Prophet-5 V standalone (pin `plugin_version` in `project.json`) |
| MIDI | IAC Driver Bus 2 (exact name) |
| Audio | BlackHole 2ch @ 96 kHz float32, channel 0 |
| MIDI config | `Noctum-Characterisation.promidi` (absolute CC) |
| Adapter revision | **7** |
| Protocol | `oscillator-static-v1` (226 cases) |
| Project | `plans/analog-osc/research/captures/arturia-prophet5-v1-r7` |
| Extractor | `oscillator-static-v1` revision 2 |

Manual session centers confirmed: Fine Tune `0.000`, Pulse Width `50%`, Filter
Env Amount `5.0`.

## Checklist

| Step | Status |
| --- | --- |
| Absolute Learn / `.promidi` import | pass |
| `devices` / `new` / `doctor` (osc 2, three waves; multi-note coherence) | pass |
| Interrupt + resume without rewriting completed | pass |
| 226 complete + `verify` | pass |
| `extract` → three NPZs × 75 notes | pass (max \|pitch error\| ≈ 11¢) |
| Measured bank (`wavetable_bank`) + coherence gate | pass |

## Prior invalid run (revision 5)

An earlier 2026-08-01 smoke on adapter revision 5 was **invalidated** on
2026-08-02: full pitch-grid overlays showed pitch-dependent spectral corruption
before bank construction, and adjacent spectral cosine failed the 0.90 gate.
Revision 5 also mislabeled Detune as dispersion and did not reset dispersion /
modulation / arp / chord / FX. Do not reuse that audio or the old 96 kHz→48 kHz
mislabeled bank.

## Notes

- Pitch often reads a few cents sharp; within the ±50¢ protocol limit.
- Lost MIDI map after reinstall previously corrupted mid-run state; remapping +
  fresh project recovered.
- Cursor/sandbox may need mic permission for BlackHole input.
- Target id in tooling is `prophet5-v1`; the durable project directory retains
  the `arturia-prophet5-v1-r7` name from the accepted session.

## Prior work citation

Protocol/extraction comparability follows Simionato & Fasciani’s public Korg
Monologue dataset ([DOI 10.5281/zenodo.15196138](https://doi.org/10.5281/zenodo.15196138),
CC-BY-4.0; [DAFx 2025 paper](https://dafx.de/paper-archive/2025/DAFx25_paper_33.pdf)).
This Prophet5 acceptance run is software-model capture, not that dataset.
