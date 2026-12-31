#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# Counts the lines of code of each program in charts.json, saga's own and the others, and draws every chart.
# With --check it writes nothing, and fails when a chart shows another number than charts.json or than the tracked files hold now.
work=count
[ "${1:-}" != --check ] || work=check
go run github.com/whaaaley/stave@v0.1.2 "$work"
