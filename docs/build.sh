#!/bin/sh
# Assembles the site in docs/site: the landing page at /, the user guide at
# /guide/ and the developer guide at /developers/. Needs mdbook and mdbook-mermaid.
set -eu
cd "$(dirname "$0")"
rm -rf site
mkdir site
cp -R landing/. site/
mdbook build user -d "$PWD/site/guide"
mdbook build dev -d "$PWD/site/developers"
