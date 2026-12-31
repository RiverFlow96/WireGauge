#!/usr/bin/env bash
# Source installation for Linux; build everything before replacing the user app.
# Native release AppImages do not install a system service or privileged helper.
set -euo pipefail
[[ $(uname -s) == Linux ]] || { echo 'Este instalador corresponde a Linux. Usa el instalador Windows del release.' >&2; exit 1; }
[[ $EUID != 0 ]] || { echo 'Ejecuta el instalador como tu usuario, no con sudo.' >&2; exit 1; }
background=no
capture=no
for arg in "$@"; do
  case "$arg" in
    --background) background=yes ;;
    --capture-support) capture=yes ;;
    *) printf 'Opción no reconocida: %s\n' "$arg" >&2; exit 2 ;;
  esac
done
src="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
dest="$data/wiregauge-app"
apps="$data/applications"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
bin="$HOME/.local/bin"
# Desktop Exec and systemd ExecStart have their own syntax, not shell syntax.
# Reject control characters and expansions in paths before generating either file.
for path in "$data" "$apps" "$units" "$bin"; do
  [[ "$path" = /* ]] || { echo 'Las rutas XDG/HOME deben ser absolutas.' >&2; exit 2; }
  case "$path" in
    *$'\n'*|*$'\r'*|*$'\t'*|*\"*|*\\*|*%*|*\$*)
      echo 'Ruta XDG/HOME con caracteres no admitidos por el launcher.' >&2; exit 2 ;;
  esac
done
command -v rustc >/dev/null 2>&1 || { echo 'Necesitas rustc para instalar.' >&2; exit 1; }
command -v cargo >/dev/null 2>&1 || { echo 'Necesitas Rust/Cargo y WebKitGTK 4.1. Consulta README.md.' >&2; exit 1; }
command -v flock >/dev/null 2>&1 || { echo 'Necesitas flock (util-linux) para verificar el bloqueo de datos.' >&2; exit 1; }
if [[ $background == yes ]] && ! systemctl --user show-environment >/dev/null 2>&1; then
  echo 'No hay una sesión de systemd de usuario; omite --background.' >&2
  exit 1
fi
native="$src/native/target"
target="$src/desktop/target"
cargo build --locked --release --features backend --bin wiregauge-backend --manifest-path "$src/native/Cargo.toml" --target-dir "$native"
[[ -x "$native/release/wiregauge-backend" ]] || exit 1
if [[ $capture == yes ]]; then
  cargo build --locked --release --bin wiregauge-capture --manifest-path "$src/native/Cargo.toml" --target-dir "$native"
  [[ -x "$native/release/wiregauge-capture" ]] || exit 1
fi
cargo build --locked --release --manifest-path "$src/desktop/Cargo.toml" --target-dir "$target"
[[ -x "$target/release/wiregauge-desktop" ]] || { echo 'La compilación no produjo wiregauge-desktop.' >&2; exit 1; }

# Close systemd-managed instances; a standalone GUI must be closed by the user.
systemctl --user stop wiregauge.service vigia.service flownet.service 2>/dev/null || true
locks_clear() {
  local name path fd
  for name in wiregauge vigia flownet; do
    path="$data/$name/service.lock"
    if [[ -L "$path" ]]; then return 1; fi
    [[ -e "$path" ]] || continue
    [[ -f "$path" && -O "$path" ]] || return 1
    exec {fd}<"$path" || return 1
    if ! flock -n -x "$fd"; then
      exec {fd}<&-
      return 1
    fi
    exec {fd}<&-
  done
}
# Legacy 0.1–0.4 Python daemons may have been opened directly. Keep the previously
# tested pidfd migration helper optional and use it only when a lock blocks an
# upgrade. No Python is required for the installed application or its service.
if ! locks_clear && [[ -x /usr/bin/python3 ]]; then
  /usr/bin/python3 "$src/packaging/stop_old.py"
fi
if ! locks_clear; then
  echo 'Hay un bloqueo activo. Cierra WireGauge/Vigía/FlowNet antes de instalar. No se modificó el historial.' >&2
  exit 1
fi

# Keep all existing, verified lock inodes held until the app files have been
# committed. This prevents a cooperating old daemon reopening during replacement.
declare -a held_locks=()
release_locks() { local fd; for fd in "${held_locks[@]}"; do exec {fd}<&-; done; held_locks=(); }
for name in wiregauge vigia flownet; do
  path="$data/$name/service.lock"
  [[ ! -L "$path" ]] || { release_locks; exit 1; }
  [[ -e "$path" ]] || continue
  [[ -f "$path" && -O "$path" ]] || { release_locks; exit 1; }
  exec {fd}<"$path"
  if ! flock -n -x "$fd"; then
    exec {fd}<&-; release_locks
    echo 'Otro proceso adquirió el bloqueo durante la instalación. Aborta sin modificar datos.' >&2; exit 1
  fi
  held_locks+=("$fd")
done

install -d "$data" "$apps" "$bin" "$units"
# Never overwrite unrelated files or symlink targets using package paths.
for path in "$dest" "$bin/wiregauge" "$apps/wiregauge.desktop" "$units/wiregauge.service"; do
  [[ ! -L "$path" && ( ! -e "$path" || -O "$path" ) ]] || { echo 'Instalación anterior no reconocida; abortando.' >&2; exit 1; }
done
if [[ -e "$bin/wiregauge" ]]; then
  [[ -f "$bin/wiregauge" ]] && grep -qE '(-m wiregauge|wiregauge-backend)' "$bin/wiregauge" || { echo 'El launcher existente no pertenece a WireGauge.' >&2; exit 1; }
fi
if [[ -e "$apps/wiregauge.desktop" ]]; then
  [[ -f "$apps/wiregauge.desktop" ]] && grep -qx 'Name=WireGauge' "$apps/wiregauge.desktop" || { echo 'Entrada de escritorio existente no reconocida.' >&2; exit 1; }
fi
if [[ -e "$units/wiregauge.service" ]]; then
  [[ -f "$units/wiregauge.service" ]] && grep -qx 'Description=WireGauge local network monitor' "$units/wiregauge.service" || { echo 'Servicio existente no reconocido.' >&2; exit 1; }
fi
# Stage all application files and launcher metadata first. The Linux renameat2
# helper atomically exchanges two owned application directories on one FS.
stage="$(mktemp -d "$data/.wiregauge-app.XXXXXX")"
work="$(mktemp -d "$data/.wiregauge-installer.XXXXXX")"
backup=""
swapped=no
had_app=no
metadata_done=no
metadata_started=no
restore_file() {
  local source="$1" target_file="$2" tmp
  if [[ -e "$source" ]]; then
    tmp="$(mktemp "$(dirname "$target_file")/.wiregauge-restore.XXXXXX")"
    cp -p -- "$source" "$tmp" && mv -Tf -- "$tmp" "$target_file"
  else
    rm -f -- "$target_file"
  fi
}
cleanup() {
  local result=$?
  set +e
  # If installation of auxiliary launchers failed, put the previous app back
  # with a single atomic exchange and restore all auxiliary files.
  if [[ $result -ne 0 && $swapped == yes && $metadata_done == no ]]; then
    if [[ $had_app == yes ]]; then
      if "$work/swap" exchange "$stage" "$dest"; then
        echo 'Aplicación anterior restaurada.' >&2
      else
        echo "No se pudo restaurar automáticamente. Aplicación anterior conservada en $stage" >&2
        stage=""
      fi
    else
      if ! "$work/swap" noreplace "$dest" "$stage"; then stage=""; fi
    fi
    if [[ $metadata_started == yes ]]; then
      restore_file "$work/old-wrapper" "$bin/wiregauge"
      restore_file "$work/old-desktop" "$apps/wiregauge.desktop"
      restore_file "$work/old-service" "$units/wiregauge.service"
    fi
  fi
  # Never delete an earlier application, even on a failed backup rename.
  if [[ $swapped == yes && $had_app == yes && $metadata_done == yes ]]; then
    [[ -z "$stage" ]] || printf 'Aplicación anterior conservada en %s\n' "$stage" >&2
    stage=""
  fi
  [[ -z "$stage" ]] || rm -rf -- "$stage"
  rm -rf -- "$work"
  release_locks
  return "$result"
}
trap cleanup EXIT
rustc --edition=2021 "$src/packaging/install_swap.rs" -o "$work/swap"
install -m 755 "$target/release/wiregauge-desktop" "$stage/wiregauge-desktop"
install -m 755 "$native/release/wiregauge-backend" "$stage/wiregauge-backend"
install -m 644 "$src/wiregauge/static/icon.svg" "$stage/icon.svg"
for name in wrapper desktop service; do
  case "$name" in wrapper) path="$bin/wiregauge";; desktop) path="$apps/wiregauge.desktop";; service) path="$units/wiregauge.service";; esac
  if [[ -f "$path" ]]; then cp -p -- "$path" "$work/old-$name"; fi
done
# Only the user's explicit --capture-support installs the existing fixed helper.
# Do this before the app swap so a declined sudo prompt leaves the old app intact.
if [[ $capture == yes ]]; then
  sudo install -D -o root -g root -m 0755 "$native/release/wiregauge-capture" /usr/local/libexec/wiregauge-capture
fi
cat > "$work/wrapper" <<WRAPPER
#!/usr/bin/env bash
set -euo pipefail
exec $(printf '%q' "$dest/wiregauge-backend") "\$@"
WRAPPER
chmod 755 "$work/wrapper"
cat > "$work/desktop" <<DESKTOP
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
if [[ -x /usr/local/libexec/wiregauge-capture ]] && [[ "$(stat -c %u /usr/local/libexec/wiregauge-capture)" == 0 ]]; then nnp=no; fi
cat > "$work/service" <<UNIT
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
if [[ -e "$dest" ]]; then
  [[ -d "$dest" ]] || { echo 'Instalación anterior no es una carpeta.' >&2; exit 1; }
  had_app=yes
  "$work/swap" exchange "$stage" "$dest" # old app now occupies stage path
else
  "$work/swap" noreplace "$stage" "$dest"
fi
swapped=yes
metadata_started=yes
# Atomic per-file replacements with the original files staged for rollback.
restore_file "$work/wrapper" "$bin/wiregauge"
restore_file "$work/desktop" "$apps/wiregauge.desktop"
restore_file "$work/service" "$units/wiregauge.service"
metadata_done=yes
if [[ $had_app == yes ]]; then
  backup="$(mktemp -d "$data/wiregauge-app.backup.XXXXXX")"
  rmdir "$backup"
  if ! "$work/swap" noreplace "$stage" "$backup"; then backup="$stage"; fi
fi
stage=""
release_locks
# Back up only exact, known legacy app entries. Data and locks are retained.
for legacy in vigia flownet; do
  case "$legacy" in
    vigia) label='Vigía'; suffix='v0.2-backup' ;;
    flownet) label='FlowNet'; suffix='v0.1-backup' ;;
  esac
  if [[ -f "$apps/$legacy.desktop" ]] && grep -qx "Name=$label" "$apps/$legacy.desktop"; then
    mv -n "$apps/$legacy.desktop" "$apps/$legacy.desktop.$suffix"
  fi
  if [[ -f "$bin/$legacy" ]] && grep -q -- "-m $legacy" "$bin/$legacy"; then
    mv -n "$bin/$legacy" "$bin/$legacy.$suffix"
  fi
  if [[ -f "$units/$legacy.service" ]] && grep -q "$label local network monitor" "$units/$legacy.service"; then
    systemctl --user disable "$legacy.service" 2>/dev/null || true
  fi
done
systemctl --user daemon-reload 2>/dev/null || true
if [[ $background == yes ]]; then
  systemctl --user enable --now wiregauge.service
fi
echo 'WireGauge está instalada. Abre WireGauge desde el launcher o ejecuta ~/.local/bin/wiregauge open.'
[[ -z "$backup" ]] || printf 'Aplicación anterior conservada en %s\n' "$backup"
echo 'El historial de red se conserva. Para captura opcional Linux, ejecuta ./install.sh --capture-support.'
