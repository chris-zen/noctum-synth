# Plan 08 Arturia live-smoke acceptance

Date: 2026-08-15  
Target: `prophet5-v1` (Prophet-5 V software; not hardware evidence)  
Adapter: revision 7, mapping fingerprint
`9816d98209944039c6414c0a48c37ccad474d445fe03d3333a6af414c0012681`  
Route: IAC Driver Bus 2 → Prophet-5 V → BlackHole 2ch, native float32 at
96 kHz, input channel 0

The revision-7 MIDI Learn map and Init preset were reloaded before acceptance.
The doctor passed all ten silence/waveform/pitch/spectral probes for each
project. Successful projects are retained locally under the ignored capture
root `plans/analog-osc/research/captures/arturia-plan08-live-smoke-20260815/`.

| Protocol | Result | Scientific fingerprint | Derived JSON SHA-256 |
| --- | --- | --- | --- |
| `control-law-cutoff-v1` | 65/65 complete; verify/extract pass | `ee00190ab1d1f3668b1213f9f68bc1072bc8b5d6a724665ced2be61215a31588` | `4ff12aaee52c2dc85916a680882bd62b486b94ab2b035d69feafbafff44deac6` |
| `control-law-resonance-v1` | 51/51 complete; verify/extract pass | `4c44073225f5a6a90f8c58965788b3615458e7c6fecbceb335aa1d6c70ec68e2` | `72072a88244311bc2de4b4b814545bd2169f3cdda5b91307b64c70f834f05be6` |
| `amp-env-shape-v1` | 68/68 complete; verify/extract pass | `2861dd62db79559e975128d5a6e97a19ce326b9e33f1ce63f66eb1b503eed669` | `21aa77633fd7cf1d0ba1ea8ab1540f1c30b71dcbf7dc9c4d574a4367e0e07a92` |
| `chain-loopback-v1` (BlackHole virtual route) | 3/3 complete; verify/extract pass | `d34f4a407b9c31b2a29cb4570911886af2f8db7fab4e309aa0b939953e0f3c89` | `87004d6a003a4bfc9bb090e2d5771c4225e628659f7272b41e9a189138904812` |
| `chain-loopback-v1` (Scarlett run 1) | 3/3 complete; verify/extract pass | `9832b2b44f47d7693cc7847aa560c4e28458d71956cfd9f5a8e50ec15eedfbb5` | `16ae0e5533174a4b4df494a59b2a48b3e6b947139951f4be3747075d92b24eec` |
| `chain-loopback-v1` (Scarlett repeat) | 3/3 complete; verify/extract pass | `9832b2b44f47d7693cc7847aa560c4e28458d71956cfd9f5a8e50ec15eedfbb5` | `7b5eb97f4f9434eb0731aa28dfeebc87362000d932927d0a7a87badac7660f35` |

Live rehearsal exposed and fixed three defects before acceptance:

- generic project creation selected Arturia oscillator 1 instead of the
  revision-7 capture source, oscillator 2;
- doctor resent the full MIDI reset before every probe and intermittently
  dropped notes; one reset per doctor session is stable;
- the resonance noise gate rejected valid low-cutoff takes near -72 dBFS; the
  protocol-specific floor is now -85 dBFS.
- the first live loopback project judged its sparse one-sample impulse by
  whole-window RMS; impulse validation now uses a -40 dBFS peak floor while the
  sweep retains its -70 dBFS RMS floor. The failed pre-fix project remains
  preserved and the corrected project uses a new scientific fingerprint.

`oscillator-static-v1` was already accepted by Plan 07. The Arturia mapping
cannot automate pitch/fine, PWM sweeps, filter envelope, or LFO rate, so those
protocols are correctly rejected as unsupported rather than claimed as live
evidence. `chain-loopback-v1` also completed a live 96 kHz CoreAudio rehearsal
through BlackHole: impulse and sweep latency were measured independently at
4160 and 6208 frames, and the latency-compensated virtual transfer was flat at
about -12.30 dB with effectively zero residual phase. This proves live
playback/capture synchronization per take, but it is not converter evidence;
the physical converter result below supersedes it for interface calibration.

The physical Scarlett 16i16 4th Gen rehearsal used Playback/Output 3 into Line
Input 3 at 96 kHz, with Output 3-4 independently routed at 0 dB. Both projects
passed capture, verify, and extraction with the same scientific fingerprint.
Silence RMS was stable at approximately -111.4 dBFS. The measured transfer was
about -5.78 dB and flat within 0.08 dB from 20 Hz to 40 kHz; the maximum
bin-for-bin magnitude difference between runs was 0.033 dB. Callback latency
varied by buffers between cases/runs, as expected, and was measured and removed
independently for every sweep rather than treated as a fixed interface delay.
