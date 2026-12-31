# WireGauge promotional media

The two 1920×1080 PNGs are original branded compositions. The radar logo is the
project's existing SVG; the dashboard and individual panels were rendered from the
actual loopback WireGauge HTTP interface using a temporary SQLite database with
synthetic network telemetry, documentation-only IP addresses, and fictional process
measurements. No privileged capture, Proton connection, IP lookup or user history
was accessed. They are not screenshots of a live connection or the native Tauri
window.

- `wiregauge-overview.png` — brand and dashboard overview.
- `wiregauge-features.png` — VPN atlas, process usage and traffic history.

To regenerate, install Playwright and a Chromium browser, then from the repository root:

```bash
PYTHONPATH=. python3 tools/render_promos.py
```

Set `WIREGAUGE_TEST_CHROMIUM=/path/to/chromium` to use a locally installed
browser. No AI model, CDN, remote fonts or external image service is used.
The images are distributed with the project under its MIT license.
