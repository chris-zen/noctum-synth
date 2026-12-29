#!/bin/sh
# Renders the sound examples of the landing page into landing/audio/. Run it after a
# change of an engine that is meant to be heard. Needs cargo and ffmpeg.
set -eu
cd "$(dirname "$0")/.."
# Leftovers of an earlier run would hide a patch that is gone or renamed.
rm -rf target/hesper-demo target/selkie/sequences target/selkie-low
cargo run -q --release -p noctum-tools --bin hesper_demo
cargo run -q --release -p noctum-tools --bin selkie_render -- --sequences
cargo run -q --release -p noctum-tools --bin selkie_render -- --sequences \
    --transpose=-12 --out target/selkie-low
mkdir -p docs/landing/audio
encode() {
    ffmpeg -v error -y -i "$1" -t 16 -af "afade=t=out:st=14.5:d=1.5,loudnorm=I=-16:TP=-1.5" -ar 48000 -b:a 128k "docs/landing/audio/$2.mp3"
}
for name in pad bass pluck; do
    encode "target/hesper-demo/hesper-$name.wav" "hesper-$name"
done
encode "target/selkie/sequences/Pad/029-PAD-Bowed Glass.wav" selkie-bowed-glass
# These two an octave down. In reserve: Pluck/Koto Bend and Pluck/Nylon Run.
encode "target/selkie-low/sequences/Pluck/032-PLUCK-Chorus Harp.wav" selkie-chorus-harp
encode "target/selkie-low/sequences/Wind/037-WIND-Breath Flute.wav" selkie-breath-flute
