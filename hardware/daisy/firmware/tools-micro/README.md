# tools-micro

On-target Daisy helpers: factory-bank QSPI layout and flasher, and a flash dump.

| Artifact | Role |
| --- | --- |
| lib | Bank size, CRC32, end-of-flash QSPI address |
| `factory-banks-flash` | Decompress zlib into SDRAM and program QSPI |
| `flash-dump` | Copy all of the QSPI flash to SDRAM, with its checksum, for the debug probe to read. Writes nothing to the flash |

```bash
cd hardware/daisy
make factory-banks-flash
make flash-dump   # flash-dumps/flash-<CRC-32>.bin, 8 MiB, in about 20 s
```
