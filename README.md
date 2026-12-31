<div align="center">

<img src="wiregauge/static/icon.svg" width="88" alt="WireGauge radar logo" />

# WireGauge

**See your network clearly.**

A native, local-first Linux network monitor. Track bandwidth, data usage, processes,
interfaces and your VPN exit country in one focused dashboard.

**[v0.4.0](CHANGELOG.md)** · **[Linux](#installation)** · **[MIT](LICENSE)**

[Features](#features) · [Installation](#installation) · [Architecture](#architecture) · [Privacy](#privacy-and-limits) · [Guía en español](docs/guide.es.md)

</div>

![WireGauge logo, real dashboard interface rendered with representative synthetic data, and product summary](docs/media/wiregauge-overview.png)

<sub>Dashboard preview rendered from WireGauge's actual local interface with synthetic telemetry. Not a screenshot of a live connection or of the native Tauri window.</sub>

## Why WireGauge?

WireGauge makes it easier to understand what's using your connection, with a design
built for monitoring rather than marketing. It runs directly on your Linux desktop,
keeps its data on your machine, and does not require a WireGauge account, a cloud
subscription or an AI model. It is designed around a native window, not a separate
browser tab.

## Features

![WireGauge features: live traffic, process attribution, VPN atlas, local history and personalization](docs/media/wiregauge-features.png)

| Capability | What you can do |
| --- | --- |
| **Live traffic** | View RX/TX rates, peaks and 30, 60 or 120-second charts. Pause the chart without pausing collection. |
| **Data consumption** | Track observed daily, monthly and recorded totals; set a monthly GB budget with visual alerts; export interface and application history as CSV. |
| **Per-application attribution** | View TCP/UDP traffic by process using NetHogs. Search application history and use a graphical Polkit authorization flow when the capture helper is installed. |
| **Interfaces and connections** | Inspect network interfaces, addresses, MACs, routes, link speeds, errors, DNS and visible TCP/UDP sockets. Run an optional gateway latency test. |
| **VPN atlas** | Browse 176 offline Natural Earth countries. Distinguish the last verified IP country from the selected destination. Request supported connections through the official Proton VPN CLI. |
| **Personalization** | Choose light or dark themes, four accent palettes, two densities, a default chart interval, reduced motion and a short optional radar startup animation. |
| **Release updates** | Manually check the stable GitHub channel. When a trusted signing key and signed binary assets are available, download and verify the complete application before explicitly applying or rolling back. |

## Installation

### EndeavourOS / Arch Linux

Install build and runtime prerequisites from the system repositories:

```bash
sudo pacman -S --needed base-devel rust webkit2gtk-4.1 pkgconf openssl curl librsvg python iproute2 iputils nethogs polkit
```

Download a source archive from [Releases](https://github.com/RiverFlow96/WireGauge/releases) or clone the repository:

```bash
git clone https://github.com/RiverFlow96/WireGauge.git
cd WireGauge
./install.sh --background --capture-support
```

Open **WireGauge** from the application launcher, or run:

```bash
~/.local/bin/wiregauge open
```

The installer builds the Rust collector and Tauri window before replacing the user
installation. It optionally installs a systemd user service (`--background`) and
the fixed privileged process-capture helper (`--capture-support`). Only the optional
helper installation requests `sudo`; the GUI, collector, API and database run as the
normal user. A build needs Cargo's dependencies and the WebKitGTK development SDK.

No Chrome installation or external browser is required to run the desktop app.
A graphical Polkit agent is needed for in-window capture authorization. On Hyprland,
see the [Spanish installation and troubleshooting guide](docs/guide.es.md).

**Upgrading an existing FlowNet or Vigía installation?** The installer recognizes
legacy services and reuses their data directory. It preserves the observed traffic
history and backs up the old launcher.

### Updates and releases

Source archives are available independently of the binary update channel. The
in-app **Settings → Updates** panel is deliberately gated: a public release alone
does not make a binary update trusted. It requires signed whole-app assets and an
independently provisioned public signing key. It never runs downloaded shell scripts
or updates the privileged helper silently.

Until that channel is provisioned, install a newer source release with the command
above. The [maintainer and rollback instructions](docs/guide.es.md#centro-de-actualizaciones-032)
describe the verified staging, atomic exchange and rollback process.

## Architecture

```mermaid
flowchart LR
    Kernel["Linux network counters"] --> Rust["Rust collector"]
    Rust -->|Local bounded pipe| API["Python monitor + loopback API"]
    API --> SQLite[("SQLite history + preferences")]
    Capture["NetHogs via fixed privileged helper"] -->|Process counters| API
    API -->|Private session URL| UI["Native Tauri / WebKitGTK window"]
    UI -->|Explicit action| API
    API -. Optional request .-> Proton["Official Proton VPN CLI"]
```

| Component | Responsibility |
| --- | --- |
| `native/` | Linux counters, deltas, monotonic time and the fixed capture helper in Rust |
| `wiregauge/` | Monitoring API, process attribution, settings, updater and SQLite persistence |
| `wiregauge/static/` | Accessible local dashboard, charts, VPN atlas and themes without runtime frontend dependencies |
| `desktop/` | Tauri 2 native window with WebKitGTK, restricted same-origin navigation and CSV exports |

The API listens only on loopback and uses a private session URL, Host/Origin checks,
bounded input, and a distinct token for process ingestion. The Tauri shell does not
expose general command-execution IPC.

## Privacy and limits

- Traffic counters measure **this Linux host**, not an entire router or all devices
  on the network. Physical and VPN tunnel totals are not added together.
- Data is recorded from the start of observation. WireGauge cannot recover usage
  before capture began, and some short-lived or encapsulated traffic may not be
  attributable to a process.
- No packet payloads, visited URLs, process arguments, WireGauge account or AI use.
  Data and preferences are stored in local SQLite; no background telemetry.
- Public IP/ISP geolocation is requested only on demand via ipwho.is. An IP country
  is an approximate exit-location indicator, not a physical location or a verified VPN server.
- VPN control requires the official Proton VPN CLI and a signed-in Proton client.
  Specific country selection depends on the user's plan; free-plan users can request
  the recommended server. WireGauge never changes the kill switch or edits VPN credentials.
- The budget only displays visual warnings; there is no bandwidth throttling or
  automatic disconnection. Gateway diagnostics are opt-in.
- Signed binary updates require a trusted signing key; the root-owned capture helper
  remains a separate, explicitly authorized installation.

Regenerate the two [promotional graphics](docs/media/README.md) locally without external assets.

See the [full guide](docs/guide.es.md#limitaciones-y-privacidad) for details and
uninstallation instructions.

## Development

Run the Python and JavaScript checks from the project root:

```bash
python3 -m unittest discover -s tests -v
node --check wiregauge/static/app.js
node tests/atlas_check.js
node tests/personalization_check.js
```

Build and test native components on a Linux machine with the prerequisites above:

```bash
cargo test --locked --manifest-path native/Cargo.toml
cargo test --manifest-path desktop/Cargo.toml
cargo build --locked --release --manifest-path native/Cargo.toml
cargo build --release --manifest-path desktop/Cargo.toml
```

For the optional browser regression test, install Playwright and Chromium,
then run `PYTHONPATH=. python3 tests/browser_check.py`. This renders the same
local web interface used by Tauri, with synthetic telemetry.

**Validation:** v0.4.0 passed 75 Python tests, JavaScript atlas and personalization
checks, source syntax checks and a Chromium smoke test across all seven views,
including mobile layout, theme and persistence. The README previews were rendered
from the actual loopback dashboard with synthetic data. Real privileged capture, Proton connections and
the Tauri/Wayland installation require a suitable Linux desktop. Browser-rendered
previews are not a substitute for those platform tests.

## Project history

| Version | Milestone |
| --- | --- |
| [0.4.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.4.0) | Startup radar and persistent dashboard personalization |
| [0.3.2](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.3.2) | Signed whole-app update center and rollback |
| [0.3.1](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.3.1) | Redesigned offline world atlas and legacy service migration fix |
| [0.3.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.3.0) | WireGauge branding, Rust collector and VPN integration |
| [0.2.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.2.0) | Vigía: native Tauri shell and instrument dashboard |
| [0.1.0](https://github.com/RiverFlow96/WireGauge/releases/tag/v0.1.0) | FlowNet: original local Linux monitoring application |

Full release notes are maintained in [CHANGELOG.md](CHANGELOG.md).
These versions retain their original source history.

## Credits & license

WireGauge is distributed under the [MIT license](LICENSE).
Map geometry comes from [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/)
(public domain); the map is shipped locally. It uses Linux network counters,
[NetHogs](https://github.com/raboof/nethogs), [Tauri](https://tauri.app/),
[WebKitGTK](https://webkitgtk.org/) and optionally the official
[Proton VPN CLI](https://protonvpn.com/support/use-linux-cli).
The project is independent of Proton VPN and is not affiliated with the provider.
The [technical references](docs/guide.es.md#fuentes-técnicas) link to their documentation.

---

<sub>WireGauge · Local-first network observability for Linux.</sub>
