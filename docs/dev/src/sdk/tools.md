# Tools

Host-only binaries are in [`noctum-tools`](https://github.com/chris-zen/noctum-synth/blob/main/noctum-tools/README.md), whose
README has the options of each:

```bash
cargo run --release -p noctum-tools --bin <name> -- [args]
```

| For | Binaries |
| --- | --- |
| Timing | `voice_block_perf`, `filter_perf`, `sequencer_perf`, `parallel_torture` |
| Filters, reverbs, sample rates | `filter_measurements`, `filter_survey`, `reverb_lab`, `sample_rate_quality` |
| Oscillator research | `analog_osc_research`, `generate_wavetable_bank`, `wavetable_listening_samples`, `osc_engine_null`, `control_divisor_null` |
| Selkie | `selkie_render` (WAV demos), `selkie_loudness` |
| Landing page sounds | `hesper_demo`, `selkie_render --sequences` |
| Programs | `factory_corpus_acceptance`, `export_rev2_patches`, `retrieve_rev2_program` |
| Audio analysis | `separate` |

Tools that need the Daisy workspace are in
[`hardware/daisy/firmware/tools-host`](https://github.com/chris-zen/noctum-synth/tree/main/hardware/daisy/firmware/tools-host).
