"""Stop only explicitly recognized previously installed app daemons; preserve their data."""
import fcntl
import json
import os
import re
import select
import signal
import stat
import time
from pathlib import Path

NAMES = ("flownet", "vigia", "wiregauge")
MODULES = {name.encode() for name in NAMES}


def validated_module(proc, uid):
    """The recorded data directory and the Python module may have different names."""
    try:
        if proc.stat().st_uid != uid:
            return None
        args = (proc / "cmdline").read_bytes().split(b"\0")
        executable = Path(os.readlink(proc / "exe")).name
        if not re.fullmatch(r"python(?:\d+(?:\.\d+)*)?t?", executable):
            return None
        if len(args) < 4 or args[1] != b"-m" or args[2] not in MODULES or args[3] != b"serve":
            return None
        return args[2].decode("ascii")
    except OSError:
        return None


def lock_released(path, timeout=10):
    """Probe the existing inode, without creating, replacing, or unlinking a lock."""
    deadline = time.monotonic() + timeout
    while True:
        try:
            fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        except FileNotFoundError:
            return True
        except OSError:
            return False
        try:
            info = os.fstat(fd)
            if info.st_uid != os.getuid() or not stat.S_ISREG(info.st_mode):
                return False
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return True
            except BlockingIOError:
                pass
        finally:
            os.close(fd)
        if time.monotonic() >= deadline:
            return False
        time.sleep(.1)


def session_pid(path):
    """Read a bounded, same-user legacy record via its verified inode.

    O_NOFOLLOW avoids accepting symlinks; O_NONBLOCK avoids a raced FIFO
    blocking installation. Older session files can be readable (0644), but
    another account must not be able to modify the recorded PID.
    """
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        info = os.fstat(fd)
        if (info.st_uid != os.getuid() or not stat.S_ISREG(info.st_mode)
                or info.st_mode & 0o022 or not (0 < info.st_size <= 4096)):
            return None
        raw = os.read(fd, 4097)
        if len(raw) > 4096:
            return None
        data = json.loads(raw)
        return data.get("pid") if isinstance(data, dict) else None
    finally:
        os.close(fd)


def stop_old(base, timeout=10):
    pending = []
    seen = set()
    for name in NAMES:
        session = base / name / "session.json"
        try:
            pid = session_pid(session)
            if type(pid) is not int or pid <= 1 or pid in seen:
                continue
            # A pidfd prevents signaling a recycled PID after identity validation.
            try:
                fd = os.pidfd_open(pid)
            except (AttributeError, OSError):
                continue
            if validated_module(Path("/proc") / str(pid), os.getuid()) is None:
                os.close(fd)
                continue
            try:
                signal.pidfd_send_signal(fd, signal.SIGTERM)
                pending.append(fd)
                seen.add(pid)
            except (OSError, AttributeError):
                os.close(fd)
        except (OSError, ValueError, AttributeError):
            continue
    # Wait for a graceful shutdown, then independently verify every historical lock.
    try:
        if pending:
            select.select(pending, [], [], timeout)
    finally:
        for fd in pending:
            os.close(fd)
    for name in NAMES:
        if not lock_released(base / name / "service.lock", timeout):
            raise SystemExit(
                f"No se liberó el bloqueo de {name}. Detén su servicio antes de instalar; "
                "el historial y los archivos de bloqueo se conservan."
            )


if __name__ == "__main__":
    stop_old(Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")))
