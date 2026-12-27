# tools-host

Host-side helpers under the firmware tree. Build for the host triple (the Daisy
workspace defaults to `thumbv7em-none-eabihf`).

```bash
HOST=$(rustc -vV | sed -n 's/^host: //p')
cargo run --release -p tools-host --target "$HOST" --bin <name> -- [args...]
```

## Tools

| Binary | Purpose |
| --- | --- |
| `factory-banks-compress` | Validate and zlib-compress the Rev2 factory `.syx` |
| `check-layout` | Fails if a firmware's functions are in the wrong memory; `make build-<profile>` runs it. With `--screen`, panel code outside D2 fails too, but for the modules that the audio and encoder tasks call. `--standalone`, for a firmware that runs from RAM alone, also fails if it has code in D2 (with `--screen`, other than screen code), or links anything that writes to the QSPI flash without `--writes-flash` |
| `keep-flash-dump` | Checks a copy of the QSPI flash against the board's checksum and keeps it under that name, never over another; `make flash-dump` runs it |

`factory-banks-compress` depends on [`tools-micro`](../tools-micro) for layout/CRC and is
invoked by `make factory-banks-flash`.
