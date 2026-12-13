# Noctum Micro screen wiring

A 3.2" 320×240 ILI9341 SPI panel (LCDWiki MSP3218) on a Daisy Seed. The
encoders' wiring is in [ENCODERS.md](ENCODERS.md).

## Connections

| Screen | Daisy | Physical pin |
| --- | --- | --- |
| VCC | 3V3 Digital | 38 |
| GND | DGND | 40 |
| CS | D7 | 8 |
| RESET | D5 | 6 |
| DC | D6 | 7 |
| SDI (MOSI) | D10 | 11 |
| SCK | D8 | 9 |
| LED (backlight) | D4 | 5 |
| SDO (MISO), test program only | D9 | 10 |

"Physical pin" is the pin of the Daisy Seed.

## Notes

- The firmware never reads from the panel, so it needs no SDO.
- Without a panel connected the firmware runs the same.

## Testing the panel

`display-test` reads the controller ID, expected `00 93 41`, then draws a test
card. From `hardware/daisy`:

```bash
./board-lock.sh cargo run --release -p noctum-micro --features screen --bin display-test
```
