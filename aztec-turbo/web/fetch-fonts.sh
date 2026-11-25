#!/usr/bin/env bash
# Downloads the Aztec brand fonts and logo into web/fonts/ and web/img/.
# Run it once, or again to refresh them. Everything is served from web/ itself because
# the page runs under COEP require-corp.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p fonts img
base=https://aztec.network
for f in ArizonaSerif-Light.woff2 ArizonaSerif-LightItalic.woff2 Oracle-Medium.woff2 OracleTriple-Medium.woff2; do
  curl -fsSL "$base/fonts/$f" -o "fonts/$f"
  echo "fonts/$f"
done
curl -fsSL "$base/icon.svg" -o img/icon.svg && echo img/icon.svg
curl -fsSL "$base/logo_new.png" -o img/logo.png && echo img/logo.png
# Signature font (SIL OFL, Google Fonts: Mrs Saint Delafield) for the "Sign" joke in the changes section.
curl -fsSL "https://fonts.gstatic.com/s/mrssaintdelafield/v14/v6-IGZDIOVXH9xtmTZfRagunqBw5WC62cK4.ttf" -o fonts/MrsSaintDelafield-Regular.ttf && echo fonts/MrsSaintDelafield-Regular.ttf
