#!/usr/bin/env bash
set -euo pipefail
code='saga|crates/saga/*.rs,:!crates/saga/benches/*,crates/saga_format/*.rs,crates/lib/*.rs saga-window|crates/saga_window/*.rs'; others='conductor|*.py,*.ts,*.tsx|https://github.com/microsoft/conductor|v0.1.57 archon|*.ts,*.tsx|https://github.com/coleam00/Archon|v0.20.2 fabro|*.rs,*.ts,*.tsx|https://github.com/fabro-sh/fabro|v0.254.0' # this project's programs as name|files, the files split by commas, then any projects to compare as name|files|repository|tag, split by spaces
check=; [ "${1:-}" != --check ] || { check=1; shift; }
out=$(cd "${1:-$(dirname "$0")/..}" && pwd)
cd "$(dirname "$0")/.."

# Writes assets/results-size.svg into the folder given, the repository root by default: lines of code, without tests, blanks, comments, generated files or fixtures.
# With --check it writes nothing and clones nothing, and fails when the chart there shows another count for one of its programs.
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# Counts the tracked files matching $2, patterns split by commas, in the repository at $1, without its tests.
# A test is a file named so or below a folder of tests, and in Rust also what follows #[cfg(test)] at the end of a source file, or the file that a mod under it names.
count() {
  local patterns; IFS=, read -ra patterns <<<"$2"
  git -C "$1" ls-files -z -- "${patterns[@]}" >"$scratch/tracked"
  folder=$1 perl -0 -ne 'chomp; next unless /\.rs$/ && open my $file, "<", "$ENV{folder}/$_"; my $text = do { local $/; <$file> } // next; my $near = $_; $near =~ s{[^/]*$}{}; my ($own) = m{([^/]*)\.rs$}; $near .= "$own/" unless $own =~ /^(main|lib|mod)$/; print "$ENV{folder}/$near$1.rs\n" while $text =~ /^#\[cfg\(test\)\]\n(?:pub(?:\(\w+\))? )?mod (\w+);/mg' "$scratch/tracked" >"$scratch/modules"
  folder=$1 perl -0 -lne 'my $path = "$ENV{folder}/$_"; print $path unless m{(^|/)(vendor|third_party|testdata|fixtures|grammars)/} || !-e $path' "$scratch/tracked" | LC_ALL=C xargs -0r awk -v modules="$scratch/modules" '
    BEGIN { while ((getline path < modules) > 0) module[path] = 1 }
    function finish() { if (!generated) total += lines; lines = block = generated = marked = 0 }
    FNR == 1 { finish(); test = FILENAME in module || FILENAME ~ /(^|\/)(tests?|__tests__)\/|[._]tests?\.[a-z]+$|(^|\/)(tests?|test_[^\/]*)\.(rs|py|c)$/ }
    { gsub(/^[ \t\r]+|[ \t\r]+$/, "") }
    (block || /^(\/\/|\/\*)/ || (FILENAME ~ /\.py$/ && /^#/)) && /Code generated|@generated/ { generated = 1 }
    block { if (at = index($0, "*/")) { block = 0; if (substr($0, at + 2) ~ /[^ \t]/ && !test) lines++ } next }
    $0 == "" || /^\/\// || (FILENAME ~ /\.py$/ && /^#/) { next }
    /^\/\*/ { block = !index($0, "*/"); next }
    marked && /^(pub(\([a-z]+\))? )?mod [a-z_]+ *\{/ && !test { test = 1; lines-- }
    { marked = FILENAME ~ /\.rs$/ && /^#\[cfg\(test\)\]/; if (!test) lines++ }
    END { finish(); print total + 0 }' | awk '{ total += $1 } END { print total + 0 }'
}

read -ra programs <<<"$code"
label=
for program in "${programs[@]}"; do
  name=${program%%|*} files=${program#*|}
  lines=$(count . "$files")
  [ "$lines" != 0 ] || { echo "loc: no lines of code in $files" >&2; exit 1; }
  printf '%s|%s\n' "$name" "$lines" >>"$scratch/rows"
  label="$label${label:+ }$name $lines"
done
if [ -n "$check" ]; then
  shown=$(sed -n 's/.*aria-label="Lines of code: \([^"]*\)".*/\1/p' "$out/assets/results-size.svg" | sed 's/, / /g; s/,//g')
  shown=$(cut -d' ' -f"1-$((2 * ${#programs[@]}))" <<<"$shown")
  [ "$shown" = "$label" ] || { echo "assets/results-size.svg shows ${shown:-no lines of code}, but the tracked files hold $label: run scripts/loc.sh" >&2; exit 1; }
  exit 0
fi
read -ra compared <<<"$others"
for other in ${compared[@]+"${compared[@]}"}; do
  read -r name files repository tag <<<"${other//|/ }"
  git clone --quiet --depth 1 --branch "$tag" "$repository" "$scratch/$name" 2>"$scratch/error" || { cat "$scratch/error" >&2; exit 1; }
  lines=$(count "$scratch/$name" "$files")
  [ "$lines" != 0 ] || { echo "loc: no lines of code in $name's $files" >&2; exit 1; }
  printf '%s %s|%s\n' "$name" "$tag" "$lines" >>"$scratch/rows"
done

awk -F'|' -v own="${#programs[@]}" '
  function commas(n) { while (match(n, /^[0-9]+[0-9][0-9][0-9]($|,)/)) { at = match(n, /[0-9][0-9][0-9]($|,)/); n = substr(n, 1, at - 1) "," substr(n, at) } return n }
  { name[NR] = $1; lines[NR] = $2; shown[NR] = commas($2); label = label (NR > 1 ? ", " : "") $1 " " shown[NR] }
  $2 > most { most = $2 }
  length($1) > longest { longest = length($1) }
  length(shown[NR]) > widest { widest = length(shown[NR]) }
  END {
    left = int(7.5 * longest) + 12; room = 720 - left - int(7.5 * widest) - 12
    printf "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 720 %d\" role=\"img\" aria-label=\"Lines of code: %s\">\n", 28 + 22 * NR, label
    print "<style>.label, .value, .title { font: 13px ui-sans-serif, system-ui, sans-serif; fill: #6e7781 } .title { font-size: 14px; font-weight: 600 } .value { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 12px } .theirs { fill: #8c959f; fill-opacity: 0.6 } .ours { fill: #2f81f7 }</style>"
    print "<text x=\"0\" y=\"16\" class=\"title\">Lines of code, without tests, blanks, comments or generated code</text>"
    for (i = 1; i <= NR; i++) {
      y = 22 + 22 * i
      printf "<text x=\"0\" y=\"%d\" class=\"label\">%s</text>\n", y, name[i]
      printf "<rect x=\"%d\" y=\"%d\" width=\"%.1f\" height=\"14\" class=\"%s\"/>\n", left, y - 11, room * lines[i] / most, i <= own ? "ours" : "theirs"
      printf "<text x=\"720\" y=\"%d\" text-anchor=\"end\" class=\"value\">%s</text>\n", y, shown[i]
    }
    print "</svg>"
  }' "$scratch/rows" >"$scratch/chart.svg"
mv "$scratch/chart.svg" "$out/assets/results-size.svg"
sed 's/|/: /' "$scratch/rows"
