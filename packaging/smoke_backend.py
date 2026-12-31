"""CI-only smoke test of the packaged Rust backend; Python is NOT shipped.
Starts a backend in an isolated temporary user-data directory, tests the real
HTTP contract, then closes parent stdin and verifies clean shutdown.
"""
from __future__ import annotations

import http.client
import json
import os
import queue
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit


def check(condition: bool, message: str) -> None:
    if not condition:
        raise RuntimeError(message)


def smoke(binary: Path, version: str) -> None:
    with tempfile.TemporaryDirectory(prefix="wiregauge-smoke-") as temp:
        env = dict(os.environ)
        env.update(XDG_DATA_HOME=temp, LOCALAPPDATA=temp, APPDATA=temp)
        env.pop("WIREGAUGE_DASHBOARD_URL", None)
        with tempfile.TemporaryFile() as errors:
            proc = subprocess.Popen(
                [str(binary.resolve()), "--parent"],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors,
                env=env,
            )
            try:
                assert proc.stdout is not None
                ready: queue.Queue[bytes] = queue.Queue(maxsize=1)
                threading.Thread(
                    target=lambda: ready.put(proc.stdout.readline(513)), daemon=True
                ).start()
                try:
                    line = ready.get(timeout=15)
                except queue.Empty:
                    raise RuntimeError("Backend no ofreció un handshake a tiempo") from None
                check(bool(re.fullmatch(rb"http://127\.0\.0\.1:[0-9]{1,5}/[A-Za-z0-9_-]{32,128}/\r?\n", line)), "Handshake privado inválido")
                parsed = urlsplit(line.strip().decode("ascii"))
                prefix = parsed.path

                def request(route: str, *, authorized: bool = True, host: str | None = None) -> tuple[int, bytes]:
                    # Direct local HTTP only: never consult proxy env or redirect.
                    conn = http.client.HTTPConnection("127.0.0.1", parsed.port, timeout=5)
                    try:
                        headers = {"Host": host} if host else {}
                        conn.request("GET", (prefix if authorized else "/") + route, headers=headers)
                        r = conn.getresponse()
                        body = r.read(2 * 1024 * 1024)
                        return r.status, body
                    finally:
                        conn.close()

                status, body = request("api/health")
                check(status == 200 and json.loads(body).get("ok") is True and json.loads(body).get("version") == version, "Health/version no coincide")
                check(request("api/health", authorized=False)[0] in (403, 404), "API sin token quedó expuesta")
                check(request("api/health", host="example.invalid")[0] in (400, 403, 404), "Host ajeno fue aceptado")
                status, body = request("")
                check(status == 200 and b"WireGauge" in body, "No se incluyó la UI")
                status, body = request("app.js")
                check(status == 200 and bool(body), "No se incluyeron los assets")
                state = {}
                for _ in range(15):
                    status, body = request("api/state")
                    check(status == 200, "No se pudo consultar estado")
                    state = json.loads(body)
                    if isinstance(state.get("interfaces"), list) and state["interfaces"]:
                        break
                    time.sleep(.4)
                check(bool(state.get("interfaces")), "No hay una interfaz observada por el backend")
                check(all(key in state for key in ("config", "live", "totals", "history")), "Contrato de estado incompleto")
                status, body = request("api/connections")
                check(status == 200 and isinstance(json.loads(body).get("rows"), list), "Contrato de conexiones incompleto")
                assert proc.stdin is not None
                proc.stdin.close()
                proc.wait(timeout=12)
                check(proc.returncode == 0, "El backend no terminó limpiamente al cerrar stdin")
                check(not proc.stdout.read(1), "Salida inesperada adicional del backend")
            finally:
                if proc.poll() is None:
                    if proc.stdin and not proc.stdin.closed:
                        proc.stdin.close()
                    try:
                        proc.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
                if proc.stdout:
                    proc.stdout.close()
                # Do not publish logs or session tokens in CI output.
        print(f"Backend Rust {version}: health, token/Host, assets, native interfaces, connections y cierre EOF verificados.")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("uso: smoke_backend.py BINARIO VERSION")
    try:
        smoke(Path(sys.argv[1]), sys.argv[2])
    except Exception as exc:
        # Only controlled RuntimeError messages are safe to print. Never echo a
        # third-party URL, private handshake, response body, or process log.
        message = str(exc) if isinstance(exc, RuntimeError) else type(exc).__name__
        raise SystemExit(f"Smoke backend: {message}") from None
