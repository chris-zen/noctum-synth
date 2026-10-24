---
name: Oscillator engines refactor
overview: Refactor live oscillators from the temporary per-source experimental facade into retained, feature-gated complete engines (BLEP and wavetable), each owning Osc 1/2, sub, noise, mix, and private state, with compiled banks and session-only selection — matching plans 02 and 14.
todos:
  - id: phase1-blep-owner
    content: Add osc-* features; implement OscillatorEngines + BlepEngine; replace Oscillators with BLEP bit identity
    status: completed
  - id: phase2-retire-facade-api
    content: Replace ExperimentalOscillatorModel control/UI API with OscillatorEngineType::ALL + session BLEP method
    status: completed
  - id: phase3-wavetable-static
    content: Add WavetableEngine with generated static banks and session BankId; no host injection
    status: completed
  - id: phase4-app-cleanup
    content: Remove disk bank loading and cfg splat from synth-app; persist engine/bank IDs in app config
    status: completed
  - id: phase5-delete-old
    content: Delete experimental_oscillator facade types and experimental-oscillators feature; grep-clean
    status: completed
  - id: verify-matrix
    content: Verify BLEP-only and osc-all builds/tests with RUST_MIN_STACK; confirm app runs without .f32le files
    status: completed
isProject: false
---

# Refactor live oscillators to complete engines

## Context (read this first)

This repo is a Prophet Rev2–inspired synthesizer. DSP lives in `synth-core` (`#![no_std]`). The desktop app is `synth-app`.

**Voice signal path today:** each voice has an `Oscillators` section that mixes Osc 1, Osc 2, sub oscillator, and noise, then the voice filter / VCA / effects take over.

**What is wrong today:** under Cargo feature `experimental-oscillators`, Osc 1 and Osc 2 are swapped for an `ExperimentalOscillatorSource` enum. Sub and noise stay outside that enum. Measured wavetable banks are loaded from disk in [`synth-app/src/main.rs`](synth-app/src/main.rs) and threaded through audio/UI constructors as `Option<WavetableBank>`. Feature `#[cfg]` attributes leak across app and core. Switching models **reconstructs** sources and drops private state.

**Target design** (already written into [`plans/analog-osc/02-replaceable-model-architecture.md`](plans/analog-osc/02-replaceable-model-architecture.md) and [`plans/analog-osc/14-desktop-audition-and-pass-through-filter.md`](plans/analog-osc/14-desktop-audition-and-pass-through-filter.md)):

- One retained owner per voice: `OscillatorEngines`.
- Each concrete engine is a **complete pre-filter source section**: Osc 1, Osc 2, sub, noise, mix, sync/glide timing, and all private history.
- A BLEP engine generates that whole section with the production BLEP family; a wavetable engine generates that whole section with wavetable Osc 1/2 (sub/noise initially keep their current algorithms but are **owned by** that engine instance).
- Engine type variants are **feature-gated**. UI iterates `OscillatorEngineType::ALL` and never writes `#[cfg]` itself.
- Engine choice and wavetable bank choice are **session-only** (may persist in app config by stable string ID). Not `ParamId`, not patch, not MIDI, not modulatable.
- Banks are **compiled static `f32` arrays** inside the wavetable engine. No disk load. No host injection.

```mermaid
flowchart TB
  Voice[VoiceBlock]
  Owner[OscillatorEngines]
  Params[OscillatorEngineParams]
  Blep[BlepEngine]
  Wt[WavetableEngine]
  Filter[Filter VCA effects]
  Voice --> Owner
  Owner --> Params
  Owner --> Blep
  Owner --> Wt
  Blep --> BlepSources[Osc1 Osc2 Sub Noise Mix]
  Wt --> WtSources[Osc1 Osc2 Sub Noise Mix]
  Owner -->|"selected engine mix"| Filter
```

## Mapping from current types to new types

| Today | Tomorrow |
|---|---|
| `ExperimentalOscillatorModel::Baseline` / `TableBlep` / `PolyBlep` | `OscillatorEngineType::Blep` with session-only BLEP method (`SawMethod` / kernel choice) |
| `ExperimentalOscillatorModel::WavetableMonologue` / `WavetableProphet5` | `OscillatorEngineType::Wavetable` with session-only `BankId` |
| `ExperimentalOscillatorSource` per Osc 1/2 | Removed; complete engines own both oscillators |
| `ExperimentalOscillatorConfig { model, monologue, prophet5 }` | `OscillatorEngines` selection + engine-owned registry |
| `set_wavetable_banks` / disk load in `main` | Deleted |
| Feature `experimental-oscillators` | Replaced by `osc-blep`, `osc-wavetable`, and meta `osc-all` |

Offline analysis (`oscillator-research`, `OscillatorResearchModel`) stays separate. Do not make registry membership imply live playability.

## Cargo features

In [`synth-core/Cargo.toml`](synth-core/Cargo.toml):

```toml
osc-blep = []
osc-wavetable = []
osc-all = ["osc-blep", "osc-wavetable"]
# Keep temporarily as alias during migration if needed, then remove:
# experimental-oscillators = ["osc-all"]
oscillator-research = ["osc-all"]  # or ["osc-blep"] + research-only deps — prefer osc-all for tools
```

Rules:

- `compile_error!` if no engine feature is enabled (same spirit as filter features).
- Production / Daisy: enable **`osc-blep` only**.
- Desktop `synth-app` default: **`osc-all`** (or `osc-blep` + `osc-wavetable`).
- Remove app-wide `#[cfg(feature = "experimental-oscillators")]` once the owner module encapsulates gating.

## Target module layout

Prefer a focused module tree under `synth-core/src/dsp/` (or `voice/` if that better matches call sites). Suggested:

```
synth-core/src/dsp/osc_engine/
  mod.rs                 # OscillatorEngineType, OscillatorEngines, OscillatorEngineParams, ALL
  blep.rs                # BlepEngine (cfg osc-blep)
  wavetable.rs           # WavetableEngine + BankId + registry (cfg osc-wavetable)
  wavetable_banks/       # generated static samples + profiles (cfg osc-wavetable)
```

Public API surface for the rest of the crate:

```rust
pub enum OscillatorEngineType {
    #[cfg(feature = "osc-blep")]
    Blep,
    #[cfg(feature = "osc-wavetable")]
    Wavetable,
}

impl OscillatorEngineType {
    /// Stable config IDs only; display names via a descriptor method.
    pub const ALL: &'static [(&'static str, Self)] = &[ /* cfg'd entries */ ];
    pub const fn name(self) -> &'static str { /* ... */ }
}

pub struct OscillatorEngineParams { /* common controls — see plan 02 */ }

pub struct OscillatorEngines { /* selected + params + cfg'd engines */ }

impl OscillatorEngines {
    pub fn select(&mut self, next: OscillatorEngineType);
    pub fn set_common_params(&mut self, params: &OscillatorEngineParams);
    pub fn handle_param(&mut self, id: ParamId, value: f32); // common ParamIds only
    pub fn next(&mut self, modulation: OscillatorModulation, ctx: &mut RenderContext) -> WideF32;
    // session-only, cfg-isolated:
    #[cfg(feature = "osc-blep")]
    pub fn set_blep_method(&mut self, method: /* existing SawMethod or small enum */);
    #[cfg(feature = "osc-wavetable")]
    pub fn set_wavetable_bank(&mut self, bank: BankId);
}
```

**Encapsulation rule:** every `#[cfg(feature = "osc-*")]` and every match on engine variants lives in `osc_engine/`. Voice, `SynthEngine`, and `synth-app` call only these methods and iterate `ALL` for UI.

## Behavioral rules (do not violate)

1. **Complete engine:** selecting Wavetable does not leave sub/noise on a shared outer mixer owned by another engine. The selected engine renders the full pre-filter mix.
2. **Retain dormant engines:** `select` must not drop/rebuild `BlepEngine` / `WavetableEngine`. Call `activate(&params)` on the newly selected engine to sync **common static controls** without resetting phase, BLEP history, wavetable phase, glide progress, or noise state.
3. **Switch safety:** keep all-notes-off + audio-block boundary for audible selection (existing control-message pattern), but do not reconstruct engines.
4. **Common vs specific:** frequency after glide/modulation is a render input. Engine-specific settings are not modulatable.
5. **Assets:** `WavetableEngine` constructs banks from `static [f32]` + existing `WavetableProfile` constants. Failures are compile/test failures, not runtime file errors.
6. **Bit identity:** a build with only `osc-blep` must match current production `EngineOscillator` + current sub/noise/mix for the same patches (golden / existing oscillator tests).

## Implementation phases

### Phase 1 — Skeleton behind the feature gate (BLEP-only path)

Goal: introduce the new types without changing audible behavior.

1. Add `osc-blep` / `osc-wavetable` / `osc-all` features; wire `synth-app` default to `osc-all`; keep Daisy / non-app on `osc-blep`.
2. Move (or wrap) today’s `Oscillators` logic into `BlepEngine`:
   - Osc 1/2 = current `EngineOscillator` (respect existing `oscillator-polyblep` if still needed as compile-time default inside Blep, or expose session method).
   - Sub = `AnalogSubOscillator`, noise = `WhiteNoise`, existing mix/sync/glide.
3. Implement `OscillatorEngines` with only `blep` compiled; `next`/`handle_param` forward to it.
4. Point `VoiceBlock` at `OscillatorEngines` instead of `Oscillators` **or** make `Oscillators` a thin typedef/wrapper that owns `OscillatorEngines` — prefer replacing `Oscillators` to avoid two owners.
5. Prove BLEP-only bit identity with existing tests (`RUST_MIN_STACK=16777216` for `synth-core` integration tests).

### Phase 2 — Replace experimental per-oscillator facade

Goal: delete `ExperimentalOscillatorSource` type alias swap.

1. Remove `type VoiceOscillator = ExperimentalOscillatorSource`.
2. Map old control API:
   - `ControlMessage::SetExperimentalOscillatorModel` → `SetOscillatorEngine(OscillatorEngineType)` (or keep a temporary alias).
   - `SynthEngine::set_experimental_oscillator_model` → `set_oscillator_engine`.
   - Delete `set_wavetable_banks` from engine once Phase 3 lands; until then do not add new call sites.
3. Session BLEP method: preserve today’s Baseline / TableBlep / PolyBlep audition by a small session setting on `BlepEngine`, **not** as separate `OscillatorEngineType` variants.
4. Update [`synth-app/src/engine.rs`](synth-app/src/engine.rs), [`params_view.rs`](synth-app/src/ui/params_view.rs), [`app.rs`](synth-app/src/ui/app.rs) to use `OscillatorEngineType::ALL` only.

### Phase 3 — WavetableEngine + compiled banks

Goal: wavetable is a complete engine with no host bank plumbing.

Before closing Phase 3, remove the four temporary Phase 2 `#[ignore]` attributes from the
live-wavetable acceptance tests in `synth-core/tests/analog_osc_research.rs` and make them pass
through `WavetableEngine` (never through the compatibility shim).

1. Extend bank generation ([`scripts/generate_measured_wavetable_bank.py`](scripts/generate_measured_wavetable_bank.py) and/or [`synth-tools` wavetable bank writer](synth-tools/src/wavetable_bank.rs)) to emit Rust `static` sample arrays (and keep profiles). Check in generated sources under `osc_engine/wavetable_banks/` (or existing profile modules). Monologue ~221k floats; Prophet-5 similar — acceptable for desktop feature-gated code.
2. Implement:

```rust
pub enum BankId { Monologue, Prophet5 }

struct WavetableBankRegistry { /* static banks */ }

struct WavetableEngine {
    registry: WavetableBankRegistry,
    selected_bank: BankId,
    osc1: /* wavetable table oscillator */,
    osc2: /* ... */,
    sub_osc: AnalogSubOscillator, // owned here; same DSP initially
    noise: WhiteNoise,
    // glide/mix/sync state mirroring BlepEngine
}
```

3. Port existing measured-table Osc 1/2 behavior from `LiveWavetable` / `WavetableTableOscillator` in [`experimental_oscillator.rs`](synth-core/src/dsp/experimental_oscillator.rs).
4. `set_wavetable_bank` updates `selected_bank` and retargets oscillators without destroying phase if the design allows; if retarget must reset phase, document that as bank-change behavior (selection of engine still preserves dormant BLEP state).

### Phase 4 — Remove disk loading and cfg splat from the app

1. Delete `load_wavetable_bank` and bank fields from [`main.rs`](synth-app/src/main.rs), [`audio.rs`](synth-app/src/audio.rs), [`settings_view.rs`](synth-app/src/ui/settings_view.rs), [`app.rs`](synth-app/src/ui/app.rs).
2. Delete `wavetable_monologue_available` / `prophet5_available` flags; UI availability = “is `Wavetable` in `ALL`” (compiled). Bank submenu lists `BankId`s from the engine descriptor.
3. Persist in app config (session restore):
   - `oscillator_engine_id: "blep" | "wavetable"`
   - `wavetable_bank_id: "monologue" | "prophet5"`
   - optional `blep_method_id`
   Resolve via `ALL` / bank list at startup; fall back to build default with a log/warning.
4. Update Osc Design ([`osc_design.rs`](synth-app/src/ui/analysis/osc_design.rs)) to preview via the same engine descriptors; no bank injection into `App::new`.

### Phase 5 — Delete the old facade

1. Remove `ExperimentalOscillatorModel`, `ExperimentalOscillatorConfig`, `ExperimentalOscillatorSource`, `ExperimentalOscillatorPreview` (or rewrite preview as a thin host helper over `OscillatorEngines` / single-engine preview).
2. Remove feature `experimental-oscillators` after aliases are gone.
3. Grep the repo for `set_wavetable_banks`, `WavetableMonologue`, `experimental_oscillator`, and leftover `#[cfg(feature = "experimental-oscillators")]`.
4. Update tool READMEs only if CLI feature flags change; do not rewrite frozen research reports.

## Tests and verification

Run with `RUST_MIN_STACK=16777216` for `synth-core` integration tests.

Minimum gates:

- BLEP-only build: existing oscillator / voice golden tests pass (bit identity).
- `osc-all` build: selecting BLEP vs Wavetable changes output; switching back does not require reconstructing engines (add a unit test that phase/history differs from a freshly constructed engine after select-away/select-back if feasible; at least assert engines are not reallocated / method does not call `new`).
- Bank select changes wavetable output; does not appear in patch serialization.
- App builds without any `target/analog-osc/banks/*.f32le` present.
- Firmware-shaped build (`osc-blep` only) does not link wavetable bank statics (check `cfg` on modules; optional `nm`/size sanity).
- UI compiles with no `#[cfg(feature = "osc-wavetable")]` outside `osc_engine` and bank-generated modules.

## Out of scope

- Patch-owned engine selection or per-note engine identity.
- Modulatable engine-specific parameters.
- New physical-model / granular engines (leave feature slots only).
- Changing offline `oscillator-research` case semantics beyond feature dependency updates.
- Rewriting frozen reports under `plans/analog-osc/research/reports/`.

## Suggested PR split (still one design)

1. **PR A:** features + `OscillatorEngines`/`BlepEngine` replacing `Oscillators`; BLEP bit identity; temporary API aliases.
2. **PR B:** `WavetableEngine` + generated static banks; delete disk/host bank plumbing; session bank ID.
3. **PR C:** delete experimental facade types; app config persistence; UI cleanup.

Do not mix unrelated dirty-tree changes (synth-capture renames, etc.) into these PRs.
