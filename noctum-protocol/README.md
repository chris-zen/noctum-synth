# noctum-protocol

The preset format of the Noctum synths, as `no_std` code without allocation. It
depends on `noctum-core` for the sequencer's patterns and on `micropb` for
Protocol Buffers. Each instrument crate turns its own sound into messages:
`noctum_hesper::instrument::preset` and `noctum_selkie::preset`, both behind the
`preset` feature.

The desktop app and the Mini keep programs in its JSON form. The Micro still
uses its own records.

The full reference, to write an editor from, is in the developer docs:
[preset format](../docs/dev/src/sdk/preset-format.md),
[parameter lists](../docs/dev/src/sdk/parameter-lists.md) and
[MIDI link](../docs/dev/src/sdk/midi-protocol.md). Keep them with the code.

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

## The link

Behind the `link` feature (it allocates): a host and a device over MIDI SysEx.

```text
F0 7D 4E 43  ver  dev  inst  class  type  seq  body…  check  F7
```

`inst` is the instrument's id, or 0 for the device; `dev` 127 is any device; a
reply repeats `seq`. The body is a message of the schema, or a block of a
program, packed 7 bytes into 8. `check` is the XOR from `ver` to the end of the
body. Every receiver takes 128 body bytes, and `Hello` → `Capabilities`
announces a longer limit. The standard Identity Request is answered too.

A program travels as `Begin`, its blocks and `End`, 4 blocks to each `Ack`.
Lost or damaged frames are sent again, and nothing changes until the whole
program has arrived and its CRC matches. A transfer silent for a second is
dropped. The other requests list a bank, keep the edit buffer in a slot, empty
a slot and choose the instrument that plays. The edit buffer is that of the
instrument that plays.

A host that sends `Subscribe` hears for a few seconds, until it renews, of what
is changed on the device: `Edit` for a value, by its place in the instrument's
list, and `Changed` for anything else, after which it asks for the edit buffer.
Both count a revision, and `Subscribe` answers with it, so that a lost report
shows. A host sends `Edit` too. `link::diff` tells which of the two a change is.

A host works a device's front panel with `Input`, and sends `Watch` to see its
screen for a few seconds, until it renews. The screen comes as `Screen`
messages: bands of rows that changed, run-length encoded and in pieces
(`link::screen`). The pieces are numbered, so that a host that missed one asks
for the whole picture.

`AskSettings` answers with the device's settings and `Set` changes one of them;
`AskStatus` answers with how it is doing. A device makes a change in its own
time, so a host waits a moment before it reads it back.

`link::Server` is a device's end, `link::Client` a host's, and
`link::file` writes a program as a `.syx` file. The Mini is a device; the
[`noctum_device`](../noctum-tools/README.md#noctum_device) tool is a host.

## Changing the schema

The generated Rust is committed. After a change of the `.proto`, with `protoc`
installed:

```bash
cargo run -p noctum-tools --bin noctum_protogen
```

A field number is never reused.

## Tests

```bash
cargo nextest run -p noctum-protocol --features standalone,link
cargo nextest run -p noctum-hesper -p noctum-selkie --test preset
```

`tests/golden/program-v1.nctm` in each instrument crate pins the bytes of one of
its programs.
