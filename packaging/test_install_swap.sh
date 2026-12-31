#!/usr/bin/env bash
# Standalone isolated test of the source installer's atomic rename helper.
set -euo pipefail
[[ $(uname -s) == Linux && $EUID != 0 ]] || exit 2
src="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
rustc --edition=2021 "$src/install_swap.rs" -o "$tmp/swap"
mkdir "$tmp/wiregauge-app" "$tmp/.wiregauge-app.stage" "$tmp/wiregauge"
printf old > "$tmp/wiregauge-app/version"
printf new > "$tmp/.wiregauge-app.stage/version"
printf history > "$tmp/wiregauge/traffic.sqlite3"
"$tmp/swap" exchange "$tmp/.wiregauge-app.stage" "$tmp/wiregauge-app"
[[ $(cat "$tmp/wiregauge-app/version") == new && $(cat "$tmp/.wiregauge-app.stage/version") == old ]]
"$tmp/swap" exchange "$tmp/.wiregauge-app.stage" "$tmp/wiregauge-app"
[[ $(cat "$tmp/wiregauge-app/version") == old && $(cat "$tmp/.wiregauge-app.stage/version") == new ]]
if "$tmp/swap" noreplace "$tmp/.wiregauge-app.stage" "$tmp/wiregauge-app" 2>/dev/null; then exit 1; fi
if "$tmp/swap" exchange "$tmp/wiregauge" "$tmp/wiregauge-app" 2>/dev/null; then exit 1; fi
ln -s "$tmp/wiregauge" "$tmp/.wiregauge-app.link"
if "$tmp/swap" exchange "$tmp/.wiregauge-app.link" "$tmp/wiregauge-app" 2>/dev/null; then exit 1; fi
[[ $(cat "$tmp/wiregauge/traffic.sqlite3") == history ]]
"$tmp/swap" noreplace "$tmp/.wiregauge-app.stage" "$tmp/wiregauge-app.backup.test"
[[ $(cat "$tmp/wiregauge-app.backup.test/version") == new && ! -e "$tmp/.wiregauge-app.stage" ]]
echo 'Installer swap: exchange, rollback, no-clobber, data and symlink guards: PASS'
