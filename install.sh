#!/usr/bin/env bash
# Build first; an unsuccessful Tauri compilation never replaces the previous installation.
set -euo pipefail
[[ $EUID != 0 ]] || { echo 'Ejecuta el instalador como tu usuario, no con sudo.' >&2; exit 1; }
src="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
dest="${XDG_DATA_HOME:-$HOME/.local/share}/vigia-app"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
bin="$HOME/.local/bin"
command -v cargo >/dev/null 2>&1 || { echo 'Necesitas Rust/Cargo y WebKitGTK 4.1. Consulta README.md.' >&2; exit 1; }
target="$src/desktop/target"
cargo build --release --manifest-path "$src/desktop/Cargo.toml" --target-dir "$target"
[[ -x "$target/release/vigia-desktop" ]] || { echo 'La compilación no produjo vigia-desktop.' >&2; exit 1; }
# Once compiled, stop only the relevant user daemons.
systemctl --user stop vigia.service flownet.service 2>/dev/null || true
# If v0.1 started independently of systemd, politely stop only its verified unprivileged
# command. Never delete the data directory or kill a PID from an unvalidated session file.
/usr/bin/python3 "$src/packaging/stop_old.py"
install -d "$dest" "$apps" "$bin" "$units"
cp -a "$src/vigia" "$dest/"
install -m 755 "$target/release/vigia-desktop" "$dest/vigia-desktop"
cat > "$bin/vigia" <<WRAPPER
#!/usr/bin/env bash
set -euo pipefail
export PYTHONPATH=$(printf '%q' "$dest")\${PYTHONPATH:+:\$PYTHONPATH}
exec /usr/bin/python3 -m vigia "\$@"
WRAPPER
chmod 755 "$bin/vigia"
install -m 644 "$src/vigia/static/icon.svg" "$dest/icon.svg"
cat > "$apps/vigia.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Vigía
Comment=Monitor de red y consumo de datos
Exec="$bin/vigia" open
Icon=$dest/icon.svg
Terminal=false
Categories=System;Monitor;Network;
StartupNotify=true
DESKTOP
cat > "$units/vigia.service" <<UNIT
[Unit]
Description=Vigía local network monitor
After=default.target

[Service]
Type=simple
ExecStart="$bin/vigia" serve
Restart=on-failure
RestartSec=3
NoNewPrivileges=yes

[Install]
WantedBy=default.target
UNIT
# Move only the known former app launcher and wrapper to backup names. No data is removed.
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
if [[ "${1:-}" == "--background" ]]; then
  systemctl --user enable --now vigia.service
fi
echo 'Vigía está instalada. Abre Vigía en el launcher o ejecuta ~/.local/bin/vigia open.'
echo 'Para consumo por aplicación: vigia capture. Nunca se abrirá un navegador automáticamente.'
