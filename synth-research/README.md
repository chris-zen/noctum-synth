# synth-research

Oscillator and voice experiments and offline comparisons, separate from
production DSP.
The library remains `no_std`; host CLIs stay in `synth-tools`.

Dependency direction:

```text
synth-desktop-prophet-rev2 ─► synth-prophet ─► synth-core
synth-tools ─► synth-research ────► synth-core
```

(`synth-research` uses `synth-prophet` in its tests only.)

`synth-core` must never depend on this crate, including optional or development
dependencies. It owns live BLEP and measured sources and their shared
DSP primitives. This crate consumes those public APIs to compare experiments
against the actual production implementations.

| Module | Purpose |
| --- | --- |
| `registry` | Model IDs, adapters, cases, events, diagnostics, and metrics |
| `chimera` | Offline prototype of a mono exciter/body voice (saw or noise into a waveguide string or a modal bank), rendered by `synth-tools`' `chimera_render` |
| `ideal_wavetable` | Generated ideal waveform bank and reference oscillator |
| `gray_box_oscillator`, `gray_box_profile` | Stateful saw-core experiment and fitted parameters |
| `target_conditioned_oscillator`, `target_conditioned_profile*` | Phase/filter fitting experiments and v1/v2 profiles |
| `nonlinear_phase_oscillator`, `nonlinear_phase_table` | Causal nonlinear-phase BLEP experiment and generated coefficients |
| `lp_blit_oscillator` | Lowpass BLIT experiment |

The registry API and ideal-reference types are re-exported at the crate root.
Research model IDs and generated artifact formats are preserved. The former
`synth-core` features `oscillator-research` and `oscillator-reference` have been
removed; import these APIs from `synth_research` directly.

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-research
cargo run --release -p synth-tools --bin analog_osc_research -- --list
```

Default SIMD width is four lanes. For alternate configurations, disable default
features and select exactly one of `wide-1`, `wide-4`, or `wide-8`. `fast-math`,
`oscillator-polyblep`, and `profiling` forward to the production dependency.

Profile fitting scripts under `plans/analog-osc/research/scripts` write generated
experimental Rust profiles here, never into `synth-core`.

The retained ideal-bank spectral analyzer is in
`scripts/analyze_wavetable_bank.py` (requires NumPy):

```bash
python3 synth-research/scripts/analyze_wavetable_bank.py target/wavetable-prototype/wavetable-f32.bin
```

Production-source adapters explicitly call `update_control` before
`render_audio`. Effective pitch and measured-support queries must follow the
control update. Experimental models retain their own scalar/reference APIs.
