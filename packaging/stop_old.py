"""Stop only explicitly recognized previously installed app daemons; preserve their data."""
import json
import os
import signal
import time
from pathlib import Path

base=Path(os.environ.get("XDG_DATA_HOME",Path.home()/".local/share"))
for name in ("flownet","vigia","wiregauge"):
    session=base/name/"session.json"
    try:
        data=json.loads(session.read_text()); pid=data.get("pid")
        if type(pid)!=int or pid<=1:continue
        proc=Path("/proc")/str(pid)
        if proc.stat().st_uid!=os.getuid():continue
        args=(proc/"cmdline").read_bytes().split(b"\0")
        # Match exact Python module and serve command, never substring/other PID.
        if len(args)<4 or args[1:4]!=[b"-m",name.encode(),b"serve"]:continue
        os.kill(pid,signal.SIGTERM)
        for _ in range(30):
            if not proc.exists():break
            time.sleep(.1)
    except (OSError,ValueError,AttributeError):continue
