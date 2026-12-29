# noctum-protocol

The preset format of the Noctum synths, as `no_std` code without allocation. It
depends on `noctum-core` for the sequencer's patterns and on `micropb` for
Protocol Buffers. Each instrument crate turns its own sound into messages:
`noctum_hesper::instrument::preset` and `noctum_selkie::preset`, both behind the
`preset` feature.

The desktop app and the Mini keep programs in its JSON form. The Micro still
uses its own records.

## JSON form

Behind the `json` feature: `json::Document`, a program with names in place of
positions, which an instrument fills (`preset::json`). Parameters are a flat map
by `ParamSpec::key`, with a switch as `true` or `false` and a choice as its
label, so keys and labels are part of the format. A layer has its key range,
transpose, level and pan, its sound and its patterns. A program that a build
cannot play whole is not loaded, so that it is never saved over.

## Records

```text
"NCTM" · format u8 · object u8
records: tag u8 (kind << 3 | 2) · length varint · message
the last record: End, with the CRC-32 of all that came before it
```

A program is a header, then for each layer its `Layer` record, its patterns and
their rows. The messages are in [`proto/noctum.proto`](proto/noctum.proto), and
`protoc` reads a program after its 6-byte prefix as a `File`. A reader holds one
record at a time, of at most 2 KB.

The steps of a row are packed bytes, with a `step_format` number per row: a
length, a mask of the steps that differ from an untouched one, then those steps,
9 bytes each in a note row and 4 in a parameter row.

A value's place in a list is its meaning, so lists only grow at their ends:
the parameters of each instrument, its choices and the choices of the sequencer.

A Talos voice has two lists, its sound (model, knobs and drive) and its mix, so
that a sound can also be kept on its own.

## Changing the schema

The generated Rust is committed. After a change of the `.proto`, with `protoc`
installed:

```bash
cargo run -p noctum-tools --bin noctum_protogen
```

A field number is never reused.

## Tests

```bash
cargo nextest run -p noctum-protocol --features standalone,alloc
cargo nextest run -p noctum-hesper -p noctum-selkie --test preset
```

`tests/golden/program-v1.nctm` in each instrument crate pins the bytes of one of
its programs.
