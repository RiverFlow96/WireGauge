#!/usr/bin/env bash
# Build first; an unsuccessful Tauri compilation never replaces the previous installation.
set -euo pipefail
[[ $EUID != 0 ]] || { echo 'Ejecuta el instalador como tu usuario, no con sudo.' >&2; exit 1; }
src="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
dest="${XDG_DATA_HOME:-$HOME/.local/share}/wiregauge-app"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
bin="$HOME/.local/bin"
command -v cargo >/dev/null 2>&1 || { echo 'Necesitas Rust/Cargo y WebKitGTK 4.1. Consulta README.md.' >&2; exit 1; }
target="$src/desktop/target"
cargo build --locked --release --manifest-path "$src/native/Cargo.toml" --target-dir "$src/native/target"
[[ -x "$src/native/target/release/wiregauge-collector" ]] || exit 1
cargo build --release --manifest-path "$src/desktop/Cargo.toml" --target-dir "$target"
[[ -x "$target/release/wiregauge-desktop" ]] || { echo 'La compilación no produjo wiregauge-desktop.' >&2; exit 1; }
if [[ " $* " == *" --capture-support "* ]]; then
  sudo install -D -o root -g root -m 0755 "$src/native/target/release/wiregauge-capture" /usr/local/libexec/wiregauge-capture
fi
# Once compiled, stop only the relevant user daemons.
systemctl --user stop wiregauge.service vigia.service flownet.service 2>/dev/null || true
# If v0.1 started independently of systemd, politely stop only its verified unprivileged
# command. Never delete the data directory or kill a PID from an unvalidated session file.
/usr/bin/python3 "$src/packaging/stop_old.py"
install -d "$dest" "$apps" "$bin" "$units"
cp -a "$src/wiregauge" "$dest/"
install -m 755 "$target/release/wiregauge-desktop" "$dest/wiregauge-desktop"
install -m 755 "$src/native/target/release/wiregauge-collector" "$dest/wiregauge-collector"
cat > "$bin/wiregauge" <<WRAPPER
#!/usr/bin/env bash
set -euo pipefail
export PYTHONPATH=$(printf '%q' "$dest")\${PYTHONPATH:+:\$PYTHONPATH}
exec /usr/bin/python3 -m wiregauge "\$@"
WRAPPER
chmod 755 "$bin/wiregauge"
install -m 644 "$src/wiregauge/static/icon.svg" "$dest/icon.svg"
cat > "$apps/wiregauge.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=WireGauge
Comment=Monitor de red y consumo de datos
Exec="$bin/wiregauge" open
Icon=$dest/icon.svg
Terminal=false
Categories=System;Monitor;Network;
StartupNotify=true
DESKTOP
nnp=yes
# Polkit must be able to elevate the fixed root-owned helper; otherwise retain NNP.
if [[ -x /usr/local/libexec/wiregauge-capture ]] && [[ "$(stat -c %u /usr/local/libexec/wiregauge-capture)" == 0 ]]; then nnp=no; fi
cat > "$units/wiregauge.service" <<UNIT
[Unit]
Description=WireGauge local network monitor
After=default.target

[Service]
Type=simple
ExecStart="$bin/wiregauge" serve
Restart=on-failure
RestartSec=3
NoNewPrivileges=$nnp

[Install]
WantedBy=default.target
UNIT
# Move only the known former app launcher and wrapper to backup names. No data is removed.
if [[ -f "$apps/vigia.desktop" ]] && grep -q '^Name=Vigía$' "$apps/vigia.desktop"; then
  mv -n "$apps/vigia.desktop" "$apps/vigia.desktop.v0.2-backup"
fi
if [[ -f "$bin/vigia" ]] && grep -q -- '-m vigia' "$bin/vigia"; then
  mv -n "$bin/vigia" "$bin/vigia.v0.2-backup"
fi
if [[ -f "$units/vigia.service" ]] && grep -q 'Vigía local network monitor' "$units/vigia.service"; then
  systemctl --user disable vigia.service 2>/dev/null || true
fi
if [[ -f "$apps/flownet.desktop" ]] && grep -q '^Name=FlowNet$' "$apps/flownet.desktop"; then
  mv -n "$apps/flownet.desktop" "$apps/flownet.desktop.v0.1-backup"
fi
if [[ -f "$bin/flownet" ]] && grep -q -- '-m flownet' "$bin/flownet"; then
  mv -n "$bin/flownet" "$bin/flownet.v0.1-backup"
fi
if [[ -f "$units/flownet.service" ]] && grep -q 'FlowNet local network monitor' "$units/flownet.service"; then
  systemctl --user disable flownet.service 2>/dev/null || true
fi
systemctl --user daemon-reload 2>/dev/null || true
if [[ " $* " == *" --background "* ]]; then
  systemctl --user enable --now wiregauge.service
fi
echo 'WireGauge está instalada. Abre WireGauge en el launcher o ejecuta ~/.local/bin/wiregauge open.'
echo 'Abre Aplicaciones → Iniciar captura. Si falta el helper: ./install.sh --capture-support.'
