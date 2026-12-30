# MIDI Link

How a host and a Noctum device talk over MIDI SysEx, for someone who writes an
editor or a librarian. The code is `link` in
[`noctum-protocol`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-protocol);
`link::Client` is a host and `link::Server` a device. The Mini is a device. The
Micro does not have the link.

The link is not the way to turn a knob from a DAW: Selkie and Talos take every
parameter as a controller or an NRPN, numbered by its position in the
[parameter list](parameter-lists.md). The charts are in the user guide, for
[Selkie](https://github.com/chris-zen/noctum-synth/blob/main/docs/user/src/instruments/selkie/midi-parameters.md)
and
[Talos](https://github.com/chris-zen/noctum-synth/blob/main/docs/user/src/instruments/talos/midi-parameters.md).

## Finding a device

A device answers the Identity Request, `F0 7E dd 06 01 F7`, where `dd` is its
number or 127:

```text
F0 7E dd 06 02 7D 4E 43 00 00 01 00 00 00 F7
```

`7D` is the non-commercial manufacturer id, `4E 43` marks Noctum, and `01` is
the protocol.

## Frames

```text
F0 7D 4E 43  ver  dev  inst  class  type  seq  body…  check  F7
```

| Byte | Meaning |
| --- | --- |
| `ver` | 1 |
| `dev` | the device's number, 0–126; 127 is any device |
| `inst` | 1 Hesper, 2 Selkie, 3 Talos; 0 the device itself |
| `class`, `type` | what it is, below |
| `seq` | 0–127; a reply repeats the request's |
| `body` | a message of the [schema](preset-format.md#schema) or a block, packed |
| `check` | XOR of every byte from `ver` to the end of the body |

The body is packed in groups of seven bytes. Each group becomes eight: first a
byte whose bit `i` is the top bit of byte `i`, then the seven bytes without
their top bits. The last group may be shorter.

Every receiver takes bodies of 128 bytes before packing. A longer limit is
announced in `Hello` and `Capabilities`; none is above 512.

Silently drop a frame whose check fails. A device answers a kind it does not
know with `Outcome` unsupported.

## Kinds

| Class, type | Kind | From | Body |
| --- | --- | --- | --- |
| 0, 1 | Outcome | device | `Outcome` |
| 1, 1 | Hello | host | `Hello` |
| 1, 2 | Capabilities | device | `Capabilities` |
| 2, 1 | Request | host | `Address` |
| 2, 2 | Begin | both | `Begin` |
| 2, 3 | Block | both | block |
| 2, 4 | End | both | empty |
| 2, 5 | Ack | both | `Progress` |
| 2, 6 | Nak | both | `Progress` |
| 2, 7 | List | host | `Bank` |
| 2, 8 | Entry | device | `Entry` |
| 2, 9 | Store | host | `Address` |
| 2, 10 | Delete | host | `Address` |
| 3, 1 | Subscribe | host | empty |
| 3, 2 | Edit | both | `Edit` |
| 3, 3 | Changed | device | `Changed` |
| 4, 1 | Select | host | empty |
| 4, 2 | AskSettings | host | empty |
| 4, 3 | Settings | device | `Settings` |
| 4, 4 | Set | host | `Set` |
| 4, 5 | AskStatus | host | empty |
| 4, 6 | Status | device | `Status` |
| 5, 1 | Input | host | `Input` |
| 5, 2 | Watch | host | `Watch` |
| 5, 3 | Screen | device | `Screen` |

`Outcome.code`: 0 ok, 1 bad CRC, 2 unsupported, 3 read only, 4 no room, 5 busy,
6 not found. Take a code you do not know as unsupported.

## A session

Send `Hello` with `protocol` 1 and the longest body you take. `Capabilities`
answers with the device's name, its longest body, the instrument that plays,
what each instrument holds (layers, banks, slots per bank, how many of the first
banks are factory banks) and whether it has a screen.

## Programs

An `Address` is the edit buffer (`place` 1) or a stored program (`place` 2,
`bank` and `slot` from 0). The edit buffer is that of the instrument that plays:
`Select` changes it, and a request for another instrument's is busy.

A program travels in the [preset format](preset-format.md) in blocks. `Begin`
has its address, its length, its CRC-32 and the bytes of each block but the
last. A block's body is its number from 0, `u16` little-endian, then its data:
`block` is at most the receiver's body limit less 2.

To write a program:

```text
host   Begin ─►                 ◄─ Ack(0)        device
host   Block × 4 ─►             ◄─ Ack(next)
…
host   End ─►                   ◄─ Outcome
```

To read one:

```text
host   Request ─►               ◄─ Begin          device
host   Ack(0) ─►                ◄─ Block × 4      (and End after the last)
host   Ack(next) ─►             ◄─ …
```

- Four blocks go to each `Ack`. `next` is the first block not yet received.
- A gap is answered with `Nak(next)`: send again from there.
- Nothing changes on the device until the whole program has arrived and its CRC
  matches. A device refuses a program that it cannot play whole.
- If the `Outcome` is lost, send `End` again for the same answer.
- A device drops a transfer that is silent for a second. `noctum-protocol`'s
  client waits 300 ms for an answer and tries 4 times, and 2 s for a write to
  end.
- A transfer is at most 1 MiB.

`List` is answered with one `Entry` per slot of the bank, its name and whether it
is empty, then `Outcome`. `Store` keeps the edit buffer in a slot and `Delete`
empties one; both are answered with `Outcome`.

## Live edit

`Subscribe` asks to hear of changes for 5 s; send it again before they run out.
It is answered with `Ack`, whose `next` is the revision of the last report.

- `Edit`: one value of the edit buffer changed, by `layer` and `position` in the
  [instrument's list](parameter-lists.md).
- `Changed`: something else changed. Ask for the edit buffer.

Each report's `revision` counts one up. A gap means that one was lost: ask for
the edit buffer. A host sends `Edit` to set a value; it is answered only if it
cannot be done, and is not reported back.

## Settings and status

`AskSettings` is answered with `Settings`, `AskStatus` with `Status`. `Set`
changes one setting and is answered with `Outcome`:

| `setting` | Setting | `value` |
| --- | --- | --- |
| 1 | the device's number | 0–126 |
| 2 | name, in `text` | — |
| 3 | MIDI channel | 0 all, or 1–16 |
| 4 | multi mode | 0, 1 |
| 5 | audio output | 0 the board's own, 1 USB |
| 6 | filter oversampling | 0 off, 1 ×2, 2 ×4 |

A device makes a change in its own time: wait a moment before reading it back.

## The front panel

`Input` does something to the panel:

| `control` | | `encoder`, `amount` |
| --- | --- | --- |
| 1 | turn the control encoder | detents |
| 2, 3, 4 | press, release, hold it | |
| 5 | turn a value encoder | which, from 0 to 3; detents |
| 6, 7 | press, release a value encoder | which |
| 8 | transport key | |
| 9 | shift | `amount` 1 down, 0 up |

`Watch` asks for the screen for 5 s, with `all` for the whole picture and
without for what changes. Neither is answered unless it cannot be done.

The screen is 320 × 240 pixels of RGB565. It comes as bands of rows, from row
`top`, each run-length encoded as `count − 1`, high byte, low byte, and cut into
`Screen` messages of at most 384 bytes: `offset` is where a piece goes in its
band's runs and `last` ends the band. `number` counts the messages; if one is
missing, ask for the whole picture.

## `.syx` files

A program in a file is the frames that would send it, without the answers:
`Begin`, its blocks of 126 bytes and `End`, to device 127, with `seq` 0.
