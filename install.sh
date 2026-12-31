#!/usr/bin/env bash
set -euo pipefail
if [[ $EUID == 0 ]]; then
  echo 'Ejecuta este instalador como tu usuario, no con sudo.' >&2; exit 1
fi
src="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
dest="${XDG_DATA_HOME:-$HOME/.local/share}/flownet-app"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
bin="$HOME/.local/bin"
install -d "$dest" "$apps" "$bin" "$units"
# Stop only our service for a clean update.
systemctl --user stop flownet.service 2>/dev/null || true
cp -a "$src/flownet" "$dest/"
cat > "$bin/flownet" <<WRAPPER
#!/usr/bin/env bash
set -euo pipefail
export PYTHONPATH=$(printf '%q' "$dest")\${PYTHONPATH:+:\$PYTHONPATH}
exec /usr/bin/python3 -m flownet "\$@"
WRAPPER
chmod 755 "$bin/flownet"
install -m 644 "$src/flownet/static/icon.svg" "$dest/icon.svg"
cat > "$apps/flownet.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=FlowNet
Comment=Monitor de red y consumo de datos
Exec="$bin/flownet" open
Icon=$dest/icon.svg
Terminal=false
Categories=System;Monitor;Network;
StartupNotify=true
DESKTOP
cat > "$units/flownet.service" <<UNIT
[Unit]
Description=FlowNet local network monitor
After=default.target

[Service]
Type=simple
ExecStart="$bin/flownet" serve
Restart=on-failure
RestartSec=3
NoNewPrivileges=yes

[Install]
WantedBy=default.target
UNIT
# Optional background monitoring between launches.
if [[ "${1:-}" == "--background" ]]; then
  systemctl --user daemon-reload
  systemctl --user enable --now flownet.service
else
  systemctl --user daemon-reload 2>/dev/null || true
fi
echo 'FlowNet instalado. Abre FlowNet en tu launcher o ejecuta ~/.local/bin/flownet open.'
echo 'Opcional: instala nethogs y ejecuta flownet capture para medir aplicaciones.'
