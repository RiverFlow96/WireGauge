"""Native CLI/Waybar integration with disposable XDG roots.

Only local kernel counters and a private fixture backend are used. No VPN,
public IP lookup, user session, or privileged capture.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import time
from urllib import request, error


def main():
    if not sys.platform.startswith("linux"):
        print("Waybar Linux-only; skipped.")
        return
    binary = Path(sys.argv[1]).resolve()
    opener = request.build_opener(request.ProxyHandler({}))
    with tempfile.TemporaryDirectory(prefix="wiregauge-waybar-") as tmp:
        root = Path(tmp)
        base = root / "not-yet-created"
        env = os.environ.copy()
        env["XDG_DATA_HOME"] = str(base)

        def run_module(expected_source):
            start = time.monotonic()
            run = subprocess.run([str(binary), "waybar"], env=env,
                                  capture_output=True, text=True, timeout=3)
            elapsed = time.monotonic() - start
            assert run.returncode == 0 and not run.stderr, run.stderr
            assert elapsed < 2.5, elapsed
            assert len(run.stdout.strip().splitlines()) == 1
            result = json.loads(run.stdout)
            assert set(result) == {"text", "tooltip", "class"}
            assert result["text"].startswith("↓ ") and "↑ " in result["text"]
            for value in result["text"].replace("↓ ", "").split("  ↑ "):
                assert value == "—" or value.endswith((" B/s"," KB/s"," MB/s"," GB/s"," TB/s")), value
            if expected_source is not None:
                assert expected_source in result["class"], result["class"]
            assert isinstance(result["tooltip"], str) and "VPN:" in result["tooltip"]
            assert "Consumo hoy:" in result["tooltip"]
            return result

        standalone = run_module("local")
        assert not base.exists(), "standalone must not create its data directory"
        assert "No disponible sin colector activo" in standalone["tooltip"]

        child = subprocess.Popen([str(binary), "--parent"], env=env,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE, text=True)
        try:
            url = child.stdout.readline().strip()
            assert url.startswith("http://127.0.0.1:")
            session_file = base / "wiregauge" / "session.json"
            original_session = session_file.read_bytes()
            secret = json.loads(original_session)
            def get(path):
                with opener.open(url + path, timeout=3) as response:
                    return json.load(response)
            # An isolated network namespace may only have loopback; deliberately
            # select an observed adapter in this disposable backend, not an
            # assumed physical uplink. The production automatic policy stays intact.
            end = time.monotonic() + 8
            while True:
                status = get("api/state")
                if status["interfaces"]:
                    if not status["selected"]:
                        select = json.dumps({"interface":status["interfaces"][0]["name"]}).encode()
                        with opener.open(request.Request(url+"api/config",data=select,
                            headers={"Content-Type":"application/json"}),timeout=2) as response:
                            assert response.status == 200
                    break
                assert time.monotonic() < end
                time.sleep(.15)
            # Make sure the actual service has collected at least one interval.
            end = time.monotonic() + 8
            while True:
                try:
                    data = get("api/waybar")
                except error.HTTPError as exc:
                    if exc.code != 503 or time.monotonic() >= end:
                        raise
                    time.sleep(.05)
                    continue
                assert data["schema"] == 1
                current = data["observation"]
                assert set(current) == {"interface", "state", "tunnel", "rx", "tx", "today", "units"}
                assert current["units"] == "bytes"
                if current["today"] is not None:
                    break
                assert time.monotonic() < end, current
                time.sleep(.15)
            for _ in range(8):
                active = run_module(None)
                if "service" in active["class"]:
                    break
                time.sleep(.05)
            else:
                raise AssertionError("Compatible backend never returned its Waybar observation")
            # Module output must not leak either private token or its URL.
            serialized = json.dumps(active)
            assert secret["capture_token"] not in serialized
            assert secret["url"].split("/")[-2] not in serialized
            assert secret["url"] not in serialized
            assert child.poll() is None and session_file.read_bytes() == original_session
            assert "No disponible sin colector activo" not in active["tooltip"]
            # Same authentication/loopback Host boundary as the main API.
            try:
                opener.open(request.Request(url + "api/waybar", headers={"Host": "example.invalid"}), timeout=2)
            except error.HTTPError as exc:
                assert exc.code == 403
            else:
                raise AssertionError("Host boundary was bypassed")
        finally:
            if child.stdin:
                child.stdin.close()
            child.wait(timeout=5)

        # A private stale session with a non-responsive peer cannot freeze the
        # Waybar module. A forged token must never reach stdout, even on errors.
        listener = socket.socket()
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(2)
        token = "fixture-token-" + "x" * 48
        dir_path = base / "wiregauge"
        session_file = dir_path / "session.json"
        session_file.write_text(json.dumps({"url":f"http://127.0.0.1:{listener.getsockname()[1]}/{token}/"}))
        # An insecure session file is not a valid destination; avoid even
        # contacting its loopback listener until it has the expected permissions.
        session_file.chmod(0o644)
        run_module("local")
        listener.settimeout(.1)
        try:
            unexpected, _ = listener.accept()
        except socket.timeout:
            pass
        else:
            unexpected.close()
            raise AssertionError("Module contacted an untrusted session")
        session_file.chmod(0o600)
        listener.settimeout(2)
        def wait_for_request():
            try:
                conn, _ = listener.accept()
                with conn:
                    conn.settimeout(1)
                    conn.recv(4096)
                    time.sleep(1.0)
            except OSError:
                pass
        server = threading.Thread(target=wait_for_request, daemon=True)
        server.start()
        try:
            stalled = run_module("local")
            assert token not in json.dumps(stalled)
        finally:
            listener.close()
            server.join(timeout=2)
        print("Waybar CLI: standalone no writes, private service reuse, token/Host isolation, bounded stale server: PASS")


if __name__ == "__main__":
    main()
