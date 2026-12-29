#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Packs the two programs of a folder with every license they carry, since the window embeds Inter and Phosphor's icons,
# whose licenses must travel with each copy. On Linux the launcher entry and the icon, in each size the hicolor theme
# has, go along in applications/ and icons/, as the user's data folder lays them out. They are named as files, since a
# packed folder would set the mode of the user's own.
# usage: scripts/ci/pack.sh <name> <folder>, both from the root, which writes <name>.tar.gz
name=${1:?the archive needs a name}
built=${2:?the folder that holds saga and saga-window}
window=crates/saga_window/assets

staging=$(mktemp -d)
packed=(saga saga-window LICENSE OFL.txt JetBrainsMono-OFL.txt PHOSPHOR-LICENSE)
cp "$built/saga" "$built/saga-window" "$staging/"
cp LICENSE "$staging/LICENSE"
cp assets/fonts/OFL.txt "$staging/OFL.txt"
cp assets/fonts/JetBrainsMono-OFL.txt "$staging/JetBrainsMono-OFL.txt"
cp assets/icons/LICENSE "$staging/PHOSPHOR-LICENSE"
if [ "$(uname)" = Linux ]; then
  packed+=(applications/saga-window.desktop)
  install -D -m 644 "$window/launcher/saga-window.desktop" "$staging/applications/saga-window.desktop"
  for size in 16 24 32 48 64 96 128 256; do
    icon=icons/hicolor/${size}x$size/apps/saga-window.png
    packed+=("$icon")
    install -D -m 644 "$window/app-icon/$size.png" "$staging/$icon"
  done
fi
tar -czf "$name.tar.gz" -C "$staging" "${packed[@]}"
rm -r "$staging"
