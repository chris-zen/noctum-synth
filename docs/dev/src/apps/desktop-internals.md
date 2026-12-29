# Desktop App Internals

How `noctum-desktop` keeps the user interface, MIDI and audio apart. The crates are in
the [Workspace Map](../sdk/workspace.md) and how an instrument plugs in is in
[Adding an Instrument](../sdk/adding-an-instrument.md#hosts). Using the app is in the
[user guide](../../guide/apps/desktop.html).

## Threading model

The user interface and MIDI callbacks do not manipulate the sound engine
directly. They write control events into a bounded `rtrb` ring buffer. The
CPAL audio callback drains those events, renders audio, and sends lightweight
feedback to the UI and analysis view. Parameter changes decoded from MIDI are
also copied into a second bounded queue. The UI drains that queue once per
frame to mirror the same value in its controls without sending it back to the
engine a second time.

A MIDI Program Change needs a file from the library. The MIDI callback passes it
to a thread of its own, which reads the patch and then sends it to both queues, so
notes keep playing meanwhile.

```mermaid
flowchart LR
    UI["egui parameter UI"]
    MIDI["MIDI input"]
    MIDIOut["MIDI output"]
    Queue["Control ring buffer"]
    UIQueue["MIDI-to-UI update ring buffer"]
    Audio["CPAL audio callback"]
    Engine["Synth"]
    Feedback["Feedback capture"]
    Analysis["Analysis viewport"]

    UI --> Queue
    UI --> MIDIOut
    MIDI --> Queue
    MIDI --> UIQueue
    UIQueue --> UI
    Queue --> Audio
    Audio --> Engine
    Engine --> Audio
    Audio --> Feedback
    Feedback --> Analysis
```

### Render threads

The callback's thread belongs to the audio system. With more than one render
thread (**Settings > Hesper > Render Threads**), it shares the voices and
effects of each period with threads of the app's own and waits until all are
done. The output is the same, bit for bit, whatever the number.

| Choice | Live sound |
|---|---|
| **Auto** | macOS: up to 3 threads, leaving two cores to the UI and the system. Elsewhere, or when macOS does not give the device's workgroup: 1 |
| **1 (serial)** | The callback renders alone |
| **2** to **4** | That many, on any system, as far as the machine has cores |

A change takes effect with **Apply changes**, which restarts the audio. The
renders of the [MCP tools](../../guide/apps/mcp.html) use the same setting; they have no deadline,
so Auto uses several threads there on every system.

The callback can only wait for threads that run when it does:

- **macOS**: the threads join the workgroup of the device's IO thread and take
  its time constraint. They need no permission. Threads cannot be pinned to
  cores. The workgroup is what matters: without it, two threads took longer
  than one.
- **Linux and Windows**: `cpal` runs the callback at normal priority unless its
  `realtime` feature is on, which this app does not set. The render threads
  have the same priority. Any busy program can then delay one of several
  threads as it can delay the one, so Auto stays at 1. Several threads by
  default need that feature, and the same promotion (`SCHED_FIFO` or RTKit,
  MMCSS on Windows) for the render threads.

Measured in the app on an M1 Max with the costliest patch
(`instrument::stress::Torture`, stacked layers), 512 frames at 48 kHz (10.67 ms), the
sequencer and analysis views drawing:

| Threads | Render average | Longest callback |
|---|---|---|
| 1 | 2.33 ms | 2.45 ms |
| 2, outside the workgroup | 3.07 ms | 3.64 ms |
| 2 | 1.21 ms | 1.44 ms |
| 3 (Auto) | 0.86 ms | 0.99 ms |
| 4 | 0.86 ms | 2.54 ms |

No callback was late in any row. With compilers and tests using every core for
two minutes, still none was late with 1 thread or Auto (longest 2.98 ms and
4.10 ms). Threads in the workgroup but without the time constraint made 6 of
5823 callbacks late, which is why they take both.

A light patch gains nothing. With four notes of the default patch the average
is about 1.4 ms either way, and the longest callback is 3.8 ms with Auto
against 1.9 ms with 1 thread: the cores clock down and the threads have to wake
up. The extra threads are room for heavy patches.
