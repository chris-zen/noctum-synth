#!/bin/sh
# Assembles the site in docs/site: the landing page at /, the user guide at
# /guide/ and the developer guide at /developers/. Needs cargo, mdbook and
# mdbook-mermaid.
#
# The guide's pictures of the front panel are the screens that the panel tests
# draw, so they are those of the code. docs/check-links.py checks the result.
set -eu
cd "$(dirname "$0")"
rm -rf site
mkdir site
cp -R landing/. site/
SAVE_SCREENS=1 cargo test -q -p noctum-hesper-panel --test golden every_screen
cargo test -q -p noctum-selkie-panel --test golden
# screens <instrument> <name>...: copies them to user/src/screens/<instrument>-<name>.png
screens() {
    from="../target/$1-screens" instrument=$1
    shift
    for name; do
        cp "$from/$name.png" "user/src/screens/$instrument-$name.png"
    done
}
rm -rf user/src/screens
mkdir user/src/screens
screens hesper \
    view-two-Patches view-two-Layers tab-00-init tab-05-far view-two-Matrix sequencer-lanes-playing-start
screens selkie \
    tab-exciter resonator-modal exciter-saw-more exciter-list matrix-full patches-factory-loaded menu
mdbook build user -d "$PWD/site/guide"
mdbook build dev -d "$PWD/site/developers"
