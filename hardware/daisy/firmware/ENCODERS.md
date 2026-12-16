# Noctum Micro encoder wiring

Five EC11 encoders with a push switch, on a Daisy Seed. Four value encoders sit
in a row under the screen, and a control encoder moves around. The screen's
wiring is in [SCREEN.md](SCREEN.md).

## Connections

| Encoder | A | B | Push |
| --- | --- | --- | --- |
| Value 1 (left) | D15, pin 22 | D16, pin 23 | D17, pin 24 |
| Value 2 | D18, pin 25 | D19, pin 26 | D20, pin 27 |
| Value 3 | D21, pin 28 | D22, pin 29 | D23, pin 30 |
| Value 4 (right) | D24, pin 31 | D25, pin 32 | D26, pin 33 |
| Control | D27, pin 34 | D28, pin 35 | D0, pin 1 |

"pin" is the physical pin of the Daisy Seed. Everything but the control push is
one run, pins 22 to 35.

## Ground

An EC11 has three terminals on one side and two on the other.

| Terminal | Connect to |
| --- | --- |
| A (outer, of the three) | A in the table above |
| Common (middle, of the three) | DGND, pin 40 |
| B (outer, of the three) | B in the table above |
| Push (one of the two) | Push in the table above |
| Push (the other) | DGND, pin 40 |

All ten ground connections can be chained into one wire to pin 40.

## Notes

- No resistors are needed: the firmware turns on the Daisy's internal pull-ups.
- Unconnected pins do nothing, so encoders can be added one at a time.
- If an encoder counts backwards, swap its A and B.
