# synth-micro-ui

Screen widgets for the Noctum Micro front panel, a 320×240 colour display.

*Layer: instrument-agnostic drawing. See the [workspace map](../docs/src/sdk/workspace.md).*

`#![no_std]`, no heap and no hardware: widgets draw on any
[`embedded-graphics`](https://docs.rs/embedded-graphics) target, so the same
code runs on the Daisy and on the computer. Shapes and fonts are hard-edged.

The firmware that drives the screen is
[`hardware/daisy/firmware/src/ui/`](../hardware/daisy/firmware/src/ui).

```bash
cargo test -p synth-micro-ui
cargo run --release -p synth-tools --bin micro_ui_preview -- target/micro-ui
```

The second command writes PNG pictures of the screen.
