<div align="center">

<img src="wiregauge/static/icon.svg" width="88" alt="WireGauge radar logo" />

# WireGauge

**See your network clearly.**

A native, local-first network monitor for Linux and Windows.
Real bandwidth, local data history, process visibility and VPN insights, powered by Rust.

**[Latest release v0.8.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0)** · **[Changelog](CHANGELOG.md)** · **[Linux / Windows](#download)** · **[MIT](LICENSE)**

[Features](#features) · [Download](#download) · [Architecture](#architecture) · [Security](#privacy-and-security) · [Guía en español](docs/guide.es.md)

</div>

![WireGauge logo and dashboard example rendered from the real interface using representative synthetic data](docs/media/wiregauge-overview.png)

<sub>Product preview from the v0.4 dashboard with synthetic telemetry; the layout is retained in the Rust migration. Not a live connection or a native Windows screenshot.</sub>

## On-demand speed test

The Speed test view measures HTTPS download and upload goodput (decimal B/s, KB/s and MB/s), median HTTP latency
and latency variation. Choose **Data saver** (up to 2.4 MB of scheduled payload) or **Extended** (up to 27.85 MB),
plus protocol overhead. Samples increase adaptively, only one test can run at a time, and cancellation stops between
bounded requests. Results are estimates of single-connection HTTPS performance, not an ISP line-rate guarantee;
the currently selected monitoring interface does not bind the test to that interface.

Tests use [Cloudflare's documented speed-test endpoints](https://github.com/cloudflare/speedtest/blob/main/README.md).
Cloudflare sees the network's public egress IP. Uploads contain only random synthetic bytes; no files, credentials,
or telemetry are sent. WireGauge does not run a test at startup, change the system's VPN, or store test results
in its history database. The operating system chooses the route. Test traffic may appear in normal traffic accounting.

## Why WireGauge?

WireGauge makes it easier to understand what's using your connection without keeping
a third-party browser tab, Python daemon or terminal open. Its **installed runtime
is Rust + Tauri with local HTML/CSS/JS**. Network observations, database, API,
application lifecycle and supported platform operations are native Rust. There is
no WireGauge account, cloud subscription, telemetry or AI usage.

## Features

![WireGauge features: VPN atlas, process attribution, and data history](docs/media/wiregauge-features.png)

| Capability | Linux | Windows |
| --- | --- | --- |
| **Live traffic** | Real kernel RX/TX, 30/60/120-second chart | Real IP Helper API interface counters, same chart |
| **Data consumption** | Daily/monthly/recorded totals, budget and CSV | Same local history, budget and CSV |
| **Interfaces** | Adapter state, addresses, MAC, MTU, link, default routes and DNS | Stable adapter GUID with friendly name, addresses, MAC, MTU, gateway and DNS |
| **Connections** | Local TCP/UDP sockets, visible process names | TCP/UDP tables via native API, visible process names; UDP peer may be unknown |
| **Bytes by process** | Optional NetHogs capture through fixed Polkit helper | Not available in this release; not estimated |
| **VPN atlas** | 176 offline countries, IP lookup, official Proton CLI connection request | Offline map and optional IP lookup; no VPN client control |
| **Waybar** | Native one-shot JSON module: live interface rates, local tunnel status and observed daily bytes when the collector is active | Not applicable |
| **Personalization** | Light/dark, four accents, two densities, chart interval, optional animated logo startup | Same |
| **Updates** | Signed per-file source updates and content-addressed AppImage block reconstruction, requiring signed release assets and an independent trusted key; v0.8.0 installers are manual | Manual NSIS release download and checksum; no automatic trusted binary update |

Data is observed per interface, not summed across physical interfaces and VPN
tunnels. WireGauge keeps real interface counters recording if metadata temporarily fails; it shows a partial state and suspends process attribution until route metadata recovers. Windows uses native IP Helper API (`GetIfTable2`, `GetAdaptersAddresses`,
`GetBestInterfaceEx`, TCP/UDP owner tables); Linux uses kernel counters, sysfs,
getifaddrs and procfs. Missing metadata/capabilities are shown explicitly.

## Differential updates

The v0.8.0 implementation calculates downloads before confirmation. A source-install
update downloads only changed managed files; an immutable AppImage can be
reconstructed from verified local and missing 1 MiB blocks. Both require
independently trusted Ed25519 signed release assets. Full download never occurs
as a silent fallback. Existing v0.5 installations need one manual bootstrap;
the published v0.8.0 contains only manual installers and SHA256SUMS (not signed differential assets). Windows NSIS remains a manual channel. See the [differential update guide](docs/differential-updates.md).

## Linux Waybar / Hyprland

WireGauge v0.8.0 includes a Waybar custom module rather
than a floating window. Run `~/.local/bin/wiregauge waybar` after a source
installation, or build the standalone read-only backend as described in the
[Waybar setup guide](docs/waybar.md). The module can run while WireGauge's window
and background service are both closed. It observes one adapter, never adds
VPN and physical counters together, and does not require root or a new daemon.

The example [Waybar configuration](packaging/waybar/config.jsonc) and
[optional CSS](packaging/waybar/style.css) are provided separately and do not
modify your existing desktop.

## Download

Releases: **[github.com/RiverFlow96/WireGauge/releases](https://github.com/RiverFlow96/WireGauge/releases)**.

The [v0.8.0 release](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0) contains both x86-64 packages and checksums. The [native CI run](https://github.com/RiverFlow96/WireGauge/actions/runs/53075837391) compiled, tested and verified both packages.

| System | Release asset | Requirements |
| --- | --- | --- |
| Linux | [AppImage 0.8.0](https://github.com/RiverFlow96/WireGauge/releases/download/v0.8.0/WireGauge-v0.8.0-linux-x86_64.AppImage) | x86-64 Linux desktop, compatible glibc/WebKitGTK runtime; FUSE or extraction mode |
| Windows | [NSIS setup 0.8.0](https://github.com/RiverFlow96/WireGauge/releases/download/v0.8.0/WireGauge-v0.8.0-windows-x86_64-setup.exe) | x86-64 Windows 10/11, Microsoft Edge WebView2 (bootstrapper included by installer configuration) |
| Both | [SHA256SUMS](https://github.com/RiverFlow96/WireGauge/releases/download/v0.8.0/SHA256SUMS) | Verify download integrity |

The checksums are **not code-signing certificates**. No Windows Authenticode or
Linux signed binary trust is claimed. The installer is intended for the current
Windows user and does not request elevated network capture. Check your release
asset against `SHA256SUMS` before opening it.

### Upgrading from v0.4.0

The legacy Python source updater looks only for a signed manifest, signature and
source-install archive. It cannot discover the v0.5.0 AppImage/NSIS as an
applicable update. Use the current official v0.8.0 release once, or build the native
source installer. Stop the old user service and close its window first.
Do not delete your legacy SQLite database. The current updater
shows the actual latest stable version, and when a newer verified-listing
installer and SHA256SUMS exist, offers them as a manual option. This does not
make unsigned binaries trusted or executable automatically.

### Linux AppImage

```bash
sha256sum -c SHA256SUMS --ignore-missing
chmod +x WireGauge-v0.8.0-linux-x86_64.AppImage
./WireGauge-v0.8.0-linux-x86_64.AppImage
```

If FUSE is unavailable, try `--appimage-extract-and-run`. The native window owns
the Rust backend on a private pipe; closing the window stops its owned process.
AppImage does not install the privileged helper or a persistent system service.

### Windows

Download the NSIS `setup.exe` from the release. In PowerShell:

```powershell
Get-FileHash .\WireGauge-v0.8.0-windows-x86_64-setup.exe -Algorithm SHA256
```

Compare it with the corresponding `SHA256SUMS` entry, then run the installer.
Open **WireGauge** from the Start menu. No Python or Node installation is needed.
An unsigned new executable can show a Windows reputation warning; verify the
source and checksum before deciding to run it.

Windows installation and real networking API execution must pass the
native Windows CI job; local cross-compilation alone does not verify them.

### Build or install from source (EndeavourOS / Arch Linux)

```bash
sudo pacman -S --needed base-devel rust webkit2gtk-4.1 pkgconf openssl curl librsvg python iproute2 iputils nethogs polkit
git clone https://github.com/RiverFlow96/WireGauge.git
cd WireGauge
./install.sh --background --capture-support
~/.local/bin/wiregauge open
```

The installer builds the Rust backend and Tauri application first. It creates a
desktop launcher and optional user systemd service (`--background`). The optional
Linux capture helper (`--capture-support`) is fixed, root-owned and explicitly
installed with permission. Python is used only by developer tooling and, if
necessary, the compatibility helper that safely stops an identified pre-v0.5
Python daemon. The new installed backend and service do not require it.

The Linux source installer reuses the existing WireGauge/Vigía/FlowNet SQLite
directory and retains the previous application for recovery. The AppImage
uses the same local data path, but must not run alongside another active backend.

See the [Spanish guide](docs/guide.es.md) for setup, troubleshooting, optional
capture, source-update signing and rollback.

## Architecture

```mermaid
flowchart LR
    Linux["Linux kernel / procfs / sysfs"] --> Core["Rust platform observations"]
    Win["Windows IP Helper API"] --> Core
    Core --> Backend["Rust monitor + private loopback HTTP"]
    Backend --> SQLite[("SQLite history + preferences")]
    Capture["Linux fixed privileged NetHogs helper"] -->|Bounded process counters| Backend
    Backend -->|Private session pipe and URL| UI["Native Tauri window"]
    UI -->|Explicit action| Backend
    Backend -. Linux optional .-> Proton["Official Proton VPN CLI"]
```

| Source | Responsibility |
| --- | --- |
| `native/src/platform/` | Native Linux and Windows observations, counters, routes and connections |
| `native/src/store.rs`, `monitor.rs` | SQLite compatibility, measured deltas, history, settings and data budgets |
| `native/src/server.rs`, `bin/wiregauge-backend.rs` | Rust loopback API, private sessions, lifecycle and file locks |
| `native/src/capture.rs`, `bin/wiregauge-capture.rs` | Linux process accounting and fixed privileged helper |
| `native/src/updater.rs`, `operations.rs` | Explicit network operations, trusted-source updater, installer release checks |
| `wiregauge/static/` | Local HTML/CSS/JS dashboard, charts and offline atlas |
| `desktop/` | Tauri native WebKitGTK (Linux) / WebView2 (Windows) shell, no generic execution IPC |

## Privacy and security

- Only this host is measured. Tunnel/physical totals are not added together.
  Unobserved usage and unsupported per-process measurements are not fabricated.
- Linux capture uses NetHogs through explicitly authorized Polkit. The GUI,
  API, database and Windows process/socket reading require no root privileges.
  No payloads, visited URLs, credentials or process command lines are retained.
- IP geolocation is optional and sends the public exit IP to ipwho.is only
  when requested. Proton CLI actions are Linux-only, explicit, and depend on
  an authenticated official client and supported plan. No kill-switch changes.
- The local API verifies the session token, Host, Origin and request sizes.
  Static routes are allowlisted; CSP prevents arbitrary scripts from loading.
  Tauri rejects external navigation and exposes no general shell execution.
- SQLite preserves local history and configuration. Locking, no-follow file
  access, schema compatibility and ownership checks protect migrations.
- Linux source-installed signed updates verify an independently provisioned
  Ed25519 key, manifest and SHA-256, exact ZIP contents, and use atomic swap
  with rollback. AppImage and Windows installers are manual; no code-signing
  or automatic trusted binary update is assumed. The privileged helper is not
  updated silently.
- Monthly budgets are visual alerts, not traffic throttling.

[Security review and validation](docs/security-review-0.5.md) · [MIT license](LICENSE).

## Development and verification

```bash
cargo test --locked --manifest-path native/Cargo.toml --features backend
cargo build --locked --manifest-path native/Cargo.toml --features backend --bin wiregauge-backend
python3 tests/native_backend_check.py native/target/debug/wiregauge-backend
node --check wiregauge/static/app.js
node tests/atlas_check.js
node tests/personalization_check.js
cargo test --locked --manifest-path desktop/Cargo.toml
cargo audit --file native/Cargo.lock
cargo audit --file desktop/Cargo.lock
```

The Python command above is a **development-only** cross-platform contract test
using a temporary database; it does not supply any app runtime. For optional
browser verification, set `WIREGAUGE_TEST_CHROMIUM` to a local Chromium executable
and rerun the contract test. Tests never request actual privileged capture,
connect to Proton, or send real public-IP lookups.

Native packaging uses [the release workflow](.github/workflows/native-packages.yml)
on Ubuntu and Windows runners. A manual workflow run produces artifacts but does
not publish; a matching version tag can publish both verified packages together.
See the security review for the exact locally verified and pending platform tests.

## Project history

| Version | Milestone |
| --- | --- |
| [0.8.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.8.0) | Native accounting hardening, Waybar, bytes/s, differential update preparation and speed test |
| [0.5.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.5.0) | Rust native backend, Windows platform and dual native packages |
| [0.4.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.4.0) | Startup radar and persistent dashboard personalization |
| [0.3.2](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.3.2) | Signed whole-app update center and rollback |
| [0.3.1](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.3.1) | Redesigned offline world atlas and legacy service migration fix |
| [0.3.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.3.0) | WireGauge branding, Rust collector and VPN integration |
| [0.2.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.2.0) | Vigía: native Tauri shell and instrument dashboard |
| [0.1.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.1.0) | FlowNet: original local Linux monitor |

The prior Python backend and its original tests remain available in the
historical v0.4.0 source tag; they are not used by the v0.5 runtime.
See [CHANGELOG.md](CHANGELOG.md) and the [legacy documentation](docs/legacy-0.4-guide.es.md).

## Credits & license

WireGauge is distributed under the [MIT license](LICENSE).
Map geometry comes from [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/)
(public domain) and is shipped locally. The app uses Linux kernel observations,
[Windows IP Helper API](https://learn.microsoft.com/windows/win32/iphlp/ip-helper-start-page),
[NetHogs](https://github.com/raboof/nethogs), [Tauri](https://tauri.app/),
[WebKitGTK](https://webkitgtk.org/), WebView2 and optionally the official
[Proton VPN CLI](https://protonvpn.com/support/use-linux-cli).
WireGauge is independent of Proton VPN and not affiliated with the provider.

---

<sub>WireGauge · Local-first network observability for Linux and Windows.</sub>
