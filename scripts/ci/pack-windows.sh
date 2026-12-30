#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Packs the Windows window with its licenses and the script that adds it to the Start menu.
# usage: scripts/ci/pack-windows.sh <saga-window.exe>, which writes saga-window-windows-x86_64.zip
program=${1:?the program to pack}

staging=$(mktemp -d)
cp "$program" LICENSE assets/fonts/OFL.txt assets/fonts/JetBrainsMono-OFL.txt crates/saga_window/assets/launcher/install-shortcut.ps1 "$staging/"
cp assets/icons/LICENSE "$staging/PHOSPHOR-LICENSE"
7z a saga-window-windows-x86_64.zip "$staging"/*
rm -r "$staging"
